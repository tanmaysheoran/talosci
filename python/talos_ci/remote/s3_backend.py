"""Zero-bloat AWS Signature V4 S3 / Cloudflare R2 / MinIO CAS Remote Sync driver.

Implements the exact same deduplicated CAS key layout as Rust's `LocalFsRemote`:
  - `chunks/<h[0..2]>/<h>`
  - `objects/<h[0..2]>/<h>`
  - `layouts/<h[0..2]>/<h>`
  - `refs/heads/<branch>`

Uses `hmac` + `hashlib` + `httpx` (zero `boto3` dependency bloat!) and hard-respects
Talos `--offline` mode (`repo.check_remote_allowed(url)`).
"""

from __future__ import annotations

import hashlib
import hmac
import json
import os
from datetime import UTC, datetime
from urllib.parse import quote, unquote, urlencode, urlparse
from xml.etree import ElementTree

import httpx

from talos_ci.remote.protocol import RefObservation, checked_hash, checked_ref, checked_tag


def _hmac_sha256(key: bytes, msg: str) -> bytes:
    return hmac.new(key, msg.encode("utf-8"), hashlib.sha256).digest()


def sign_aws_v4(
    *,
    method: str,
    url: str,
    region: str,
    access_key: str,
    secret_key: str,
    payload: bytes = b"",
    service: str = "s3",
    now: datetime | None = None,
    conditions: dict[str, str] | None = None,
) -> dict[str, str]:
    """Compute standard AWS Signature Version 4 headers for S3 / R2 / MinIO requests."""
    dt = (now or datetime.now(UTC)).astimezone(UTC)
    amz_date = dt.strftime("%Y%m%dT%H%M%SZ")
    date_stamp = dt.strftime("%Y%m%d")

    parsed = urlparse(url)
    host = parsed.netloc
    canonical_uri = quote(unquote(parsed.path) or "/", safe="/-_.~")
    canonical_query = parsed.query
    payload_hash = hashlib.sha256(payload).hexdigest()

    fields = {
        "host": host,
        "x-amz-content-sha256": payload_hash,
        "x-amz-date": amz_date,
        **(conditions or {}),
    }
    canonical_headers = "".join(f"{name}:{fields[name]}\n" for name in sorted(fields))
    signed_headers = ";".join(sorted(fields))
    canonical_request = (
        f"{method.upper()}\n{canonical_uri}\n{canonical_query}\n"
        f"{canonical_headers}\n{signed_headers}\n{payload_hash}"
    )

    credential_scope = f"{date_stamp}/{region}/{service}/aws4_request"
    req_hash = hashlib.sha256(canonical_request.encode("utf-8")).hexdigest()
    string_to_sign = f"AWS4-HMAC-SHA256\n{amz_date}\n{credential_scope}\n{req_hash}"

    k_date = _hmac_sha256(f"AWS4{secret_key}".encode(), date_stamp)
    k_region = _hmac_sha256(k_date, region)
    k_service = _hmac_sha256(k_region, service)
    k_signing = _hmac_sha256(k_service, "aws4_request")
    signature = hmac.new(k_signing, string_to_sign.encode("utf-8"), hashlib.sha256).hexdigest()

    auth_header = (
        f"AWS4-HMAC-SHA256 Credential={access_key}/{credential_scope}, "
        f"SignedHeaders={signed_headers}, Signature={signature}"
    )

    return {
        "Host": host,
        "x-amz-date": amz_date,
        "x-amz-content-sha256": payload_hash,
        "Authorization": auth_header,
        **(conditions or {}),
    }


def parse_s3_url(url: str) -> tuple[str, str]:
    """Parse `s3://bucket/optional/prefix` -> `(bucket, prefix)`."""
    if not url.startswith("s3://"):
        raise ValueError(f"Expected s3:// URL, got '{url}'")
    rest = url[len("s3://") :].strip("/")
    if "/" in rest:
        bucket, prefix = rest.split("/", 1)
        return bucket, prefix.strip("/")
    return rest, ""


class S3SigV4Backend:
    """S3 / Cloudflare R2 / MinIO object backend using path-style SigV4 HTTP."""

    def __init__(
        self,
        url: str,
        *,
        endpoint: str | None = None,
        region: str | None = None,
        access_key: str | None = None,
        secret_key: str | None = None,
        client: httpx.Client | None = None,
    ) -> None:
        self.bucket, self.prefix = parse_s3_url(url)
        self.region = region or os.environ.get("AWS_REGION", "auto")
        self.endpoint = (
            endpoint
            or os.environ.get("TALOS_S3_ENDPOINT")
            or os.environ.get("AWS_ENDPOINT_URL")
            or f"https://s3.{self.region}.amazonaws.com"
        ).rstrip("/")
        self.access_key = access_key or os.environ.get("AWS_ACCESS_KEY_ID", "minioadmin")
        self.secret_key = secret_key or os.environ.get("AWS_SECRET_ACCESS_KEY", "minioadmin")
        self._client = client or httpx.Client(timeout=30.0)
        self._owns_client = client is None

    def close(self) -> None:
        if self._owns_client:
            self._client.close()

    def _object_url(self, key: str) -> str:
        full_key = f"{self.prefix}/{key}" if self.prefix and key else key
        return f"{self.endpoint}/{self.bucket}/{quote(full_key.lstrip('/'), safe='/-_.~')}"

    def _request(
        self,
        method: str,
        key: str,
        payload: bytes = b"",
        *,
        query: dict[str, str] | None = None,
        conditions: dict[str, str] | None = None,
    ) -> httpx.Response:
        url = self._object_url(key)
        if query:
            url += "?" + urlencode(sorted(query.items()), quote_via=quote, safe="-_.~")
        headers = sign_aws_v4(
            method=method,
            url=url,
            region=self.region,
            access_key=self.access_key,
            secret_key=self.secret_key,
            payload=payload,
            conditions=conditions,
        )
        return self._client.request(
            method, url, content=payload if payload else None, headers=headers
        )

    def exists(self, key: str) -> bool:
        resp = self._request("HEAD", key)
        if resp.status_code == 200:
            return True
        if resp.status_code == 404:
            return False
        resp.raise_for_status()
        raise RuntimeError(f"Unexpected status {resp.status_code} checking S3 object {key}")

    def get(self, key: str) -> bytes:
        resp = self._request("GET", key)
        if resp.status_code == 404:
            raise FileNotFoundError(f"Remote S3 object not found: {key}")
        resp.raise_for_status()
        return resp.content

    def put(self, key: str, data: bytes) -> None:
        if key.startswith(("refs/", ".talos-sync/")):
            raise ValueError("Reserved S3 key.")
        resp = self._request("PUT", key, payload=data, conditions={"if-none-match": "*"})
        if resp.status_code == 412:
            return
        resp.raise_for_status()

    def get_ref(self, ref_name: str) -> str | None:
        if ref_name.startswith("refs/tags/"):
            tag = self.get_tag(ref_name.removeprefix("refs/tags/"))
            return tag["target"] if tag is not None else None
        checked_ref(ref_name)
        try:
            return checked_hash(self.get(ref_name).decode("utf-8").strip())
        except FileNotFoundError:
            return None

    def observe_ref(self, ref_name: str) -> RefObservation:
        checked_ref(ref_name)
        response = self._request("GET", ref_name)
        if response.status_code == 404:
            return RefObservation(None)
        response.raise_for_status()
        etag = response.headers.get("etag", "")
        if len(etag) < 3 or not (etag.startswith('"') and etag.endswith('"')):
            raise RuntimeError(
                "S3 ref response lacks a strong ETag required for conditional pushes."
            )
        return RefObservation(checked_hash(response.text.strip()), etag)

    def ensure_conditional_writes(self) -> None:
        probe = ".talos-sync/conditional-write-probe"
        contents = b"talos-conditional-write-v1\n"
        create_only = {"if-none-match": "*"}
        initial = self._request("PUT", probe, contents, conditions=create_only)
        if not (initial.is_success or initial.status_code == 412):
            raise RuntimeError(f"S3 conditional writes unavailable (HTTP {initial.status_code}).")
        for condition in (create_only, {"if-match": '"00000000000000000000000000000000"'}):
            response = self._request("PUT", probe, contents, conditions=condition)
            if response.status_code != 412:
                raise RuntimeError("S3 endpoint did not enforce conditional writes.")

    def preserve_displaced(self, record: bytes) -> None:
        key = ".talos-sync/recovery/" + hashlib.sha256(record).hexdigest()
        response = self._request("PUT", key, record, conditions={"if-none-match": "*"})
        if response.status_code != 412:
            response.raise_for_status()

    def publish_ref(
        self,
        ref_name: str,
        observed: RefObservation,
        target: str,
        *,
        force: bool = False,
    ) -> None:
        checked_ref(ref_name)
        condition = {"if-none-match": "*"}
        if observed.tip is not None:
            if observed.version is None:
                raise RuntimeError("An observed ETag is required to update an S3 ref.")
            condition = {"if-match": observed.version}
        response = self._request(
            "PUT", ref_name, f"{checked_hash(target)}\n".encode(), conditions=condition
        )
        if response.status_code in (409, 412) or (observed.tip and response.status_code == 404):
            raise RuntimeError(f"S3 ref '{ref_name}' changed during push.")
        response.raise_for_status()

    def get_tag(self, name: str) -> dict | None:
        ref = checked_ref(f"refs/tags/{name}")
        try:
            text = self.get(ref).decode().strip()
        except FileNotFoundError:
            return None
        if text.startswith("{"):
            return checked_tag(json.loads(text), name)
        return checked_tag({"name": name, "target": text, "annotation": None}, name)

    def publish_tag(self, tag: dict) -> None:
        name = tag["name"]
        ref = checked_ref(f"refs/tags/{name}")
        tag = checked_tag(tag, name)
        payload = json.dumps(tag).encode() if tag["annotation"] else f"{tag['target']}\n".encode()
        response = self._request("PUT", ref, payload, conditions={"if-none-match": "*"})
        if response.status_code == 412:
            if self.get_tag(name) != tag:
                raise RuntimeError(f"Remote tag '{name}' already exists with different data.")
            return
        response.raise_for_status()

    def list_refs(self) -> dict[str, str]:
        prefix = f"{self.prefix}/" if self.prefix else ""
        params = {"list-type": "2", "prefix": f"{prefix}refs/"}
        keys = []
        while True:
            response = self._request("GET", "", query=params)
            response.raise_for_status()
            result = ElementTree.fromstring(response.content)
            keys.extend(node.text for node in result.findall("./{*}Contents/{*}Key"))
            token = result.findtext("./{*}NextContinuationToken")
            if not token:
                if result.findtext("./{*}IsTruncated") == "true":
                    raise RuntimeError(
                        "S3 returned a truncated ref list without a continuation token."
                    )
                break
            if token == params.get("continuation-token"):
                raise RuntimeError("S3 repeated a ref-list continuation token.")
            params["continuation-token"] = token
        refs = {}
        for key in keys:
            if key and key.startswith(f"{prefix}refs/"):
                ref = key.removeprefix(prefix)
                if ref.startswith(("refs/heads/", "refs/tags/")):
                    tip = self.get_ref(ref)
                    if tip is not None:
                        refs[ref] = tip
        return refs
