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
from importlib.metadata import entry_points
from pathlib import Path
from typing import Any
from urllib.parse import quote, urlparse

import httpx

from talos_ci.vcs import TalosRepository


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
) -> dict[str, str]:
    """Compute standard AWS Signature Version 4 headers for S3 / R2 / MinIO requests."""
    dt = (now or datetime.now(UTC)).astimezone(UTC)
    amz_date = dt.strftime("%Y%m%dT%H%M%SZ")
    date_stamp = dt.strftime("%Y%m%d")

    parsed = urlparse(url)
    host = parsed.netloc
    canonical_uri = quote(parsed.path or "/", safe="/-_.~")
    canonical_query = parsed.query
    payload_hash = hashlib.sha256(payload).hexdigest()

    canonical_headers = (
        f"host:{host}\n"
        f"x-amz-content-sha256:{payload_hash}\n"
        f"x-amz-date:{amz_date}\n"
    )
    signed_headers = "host;x-amz-content-sha256;x-amz-date"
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
        full_key = f"{self.prefix}/{key}" if self.prefix else key
        return f"{self.endpoint}/{self.bucket}/{full_key.lstrip('/')}"

    def _request(self, method: str, key: str, payload: bytes = b"") -> httpx.Response:
        url = self._object_url(key)
        headers = sign_aws_v4(
            method=method,
            url=url,
            region=self.region,
            access_key=self.access_key,
            secret_key=self.secret_key,
            payload=payload,
        )
        return self._client.request(method, url, content=payload if payload else None, headers=headers)

    def exists(self, key: str) -> bool:
        resp = self._request("HEAD", key)
        if resp.status_code == 200:
            return True
        if resp.status_code in (404, 400):
            return False
        resp.raise_for_status()
        return False

    def get(self, key: str) -> bytes:
        resp = self._request("GET", key)
        if resp.status_code == 404:
            raise FileNotFoundError(f"Remote S3 object not found: {key}")
        resp.raise_for_status()
        return resp.content

    def put(self, key: str, data: bytes) -> None:
        resp = self._request("PUT", key, payload=data)
        resp.raise_for_status()

    def get_ref(self, ref_name: str) -> str | None:
        try:
            raw = self.get(ref_name)
        except FileNotFoundError:
            return None
        return raw.decode("utf-8").strip()

    def put_ref(self, ref_name: str, target_hex: str) -> None:
        self.put(ref_name, f"{target_hex}\n".encode())


def _chunk_key(h: str) -> str:
    return f"chunks/{h[:2]}/{h}"


def _object_key(h: str) -> str:
    return f"objects/{h[:2]}/{h}"


def _layout_key(h: str) -> str:
    return f"layouts/{h[:2]}/{h}"


def _is_s3_url(url: str) -> bool:
    return url.startswith("s3://")


def _backend(url: str, *, spec: dict, client: httpx.Client | None):
    scheme = urlparse(url).scheme if "://" in url else "file"
    factories = entry_points(group="talos_ci.remote_backends", name=scheme)
    if factories:
        if len(factories) != 1:
            raise ValueError(f"Multiple remote backends registered for '{scheme}'.")
        factory = next(iter(factories)).load()
        if factory is native_file_backend:
            return None
        return factory(url, endpoint=spec.get("endpoint"), region=spec.get("region"), client=client)
    if _is_s3_url(url):
        return S3SigV4Backend(url, endpoint=spec.get("endpoint"), region=spec.get("region"), client=client)
    if scheme in {"http", "https"}:
        from talos_ci.remote.http import HttpRemoteBackend

        return HttpRemoteBackend(url, client=client)
    if scheme and scheme != "file":
        raise ValueError(f"No remote backend for '{scheme}'.")
    return None


def native_file_backend():
    """Marker for the native local filesystem transfer implementation."""


def _remote_spec(repo: TalosRepository, remote: str) -> dict:
    if remote.startswith(("https://", "http://")):
        return {"url": remote}
    remotes = repo.remote_list()
    if remote not in remotes:
        raise ValueError(f"Unknown remote '{remote}'")
    return remotes[remote]


def push_remote(
    repo: TalosRepository,
    remote_name: str = "origin",
    *,
    branch: str | None = None,
    s3_client: httpx.Client | None = None,
) -> dict[str, Any]:
    """Push a branch to either a Rust `LocalFsRemote` or an S3/R2/MinIO remote."""
    spec = _remote_spec(repo, remote_name)
    url = spec["url"]
    repo.check_remote_allowed(url)

    backend = _backend(url, spec=spec, client=s3_client)
    if backend is None:
        return repo.push_local_remote(remote_name, branch=branch)

    target_branch = branch or repo.status().get("branch") or "main"
    ref_name = target_branch if target_branch.startswith("refs/") else f"refs/heads/{target_branch}"

    chunks_tx = chunks_skip = layouts_tx = layouts_skip = objs_tx = objs_skip = 0
    bytes_tx = bytes_dedup = 0

    try:
        inv = repo.collect_sync_inventory(target_branch)
        atomic = getattr(backend, "compare_and_swap_ref", None)
        expected = backend.get_ref(ref_name) if atomic else None
        batch_missing = getattr(backend, "missing", None)
        missing = batch_missing([_chunk_key(ch) for ch in inv["chunks"]]) if batch_missing else None
        for ch in inv["chunks"]:
            raw = repo.export_raw_blob("chunk", ch)
            key = _chunk_key(ch)
            present = key not in missing if missing is not None else backend.exists(key)
            if present:
                chunks_skip += 1
                bytes_dedup += len(raw)
            else:
                backend.put(key, raw)
                chunks_tx += 1
                bytes_tx += len(raw)

        for lh in inv["layouts"]:
            raw = repo.export_raw_blob("layout", lh)
            key = _layout_key(lh)
            if backend.exists(key):
                layouts_skip += 1
                bytes_dedup += len(raw)
            else:
                backend.put(key, raw)
                layouts_tx += 1
                bytes_tx += len(raw)

        for oh in inv["objects"]:
            raw = repo.export_raw_blob("object", oh)
            key = _object_key(oh)
            if backend.exists(key):
                objs_skip += 1
                bytes_dedup += len(raw)
            else:
                backend.put(key, raw)
                objs_tx += 1
                bytes_tx += len(raw)

        if atomic:
            atomic(ref_name, expected, inv["snapshot_id"])
        else:
            backend.put_ref(ref_name, inv["snapshot_id"])
    finally:
        backend.close()

    return {
        "direction": "push",
        "remote": remote_name,
        "branch": target_branch,
        "snapshot_id": inv["snapshot_id"],
        "objects_transferred": objs_tx,
        "objects_skipped": objs_skip,
        "layouts_transferred": layouts_tx,
        "layouts_skipped": layouts_skip,
        "chunks_transferred": chunks_tx,
        "chunks_skipped": chunks_skip,
        "lazy_chunks_deferred": 0,
        "bytes_transferred": bytes_tx,
        "bytes_deduplicated": bytes_dedup,
    }


def _layout_chunk_hashes(layout_obj: dict[str, Any]) -> list[str]:
    out: list[str] = []
    if layout_obj.get("encoding") == "raw-cdc" or "chunks" in layout_obj:
        for c in layout_obj.get("chunks", []):
            out.append(str(c["hash"]))
    else:
        head = layout_obj.get("head")
        if isinstance(head, dict) and "hash" in head:
            out.append(str(head["hash"]))
        for c in layout_obj.get("cells", []):
            if "geom" in c:
                out.append(str(c["geom"]))
        for stream_key in ("aux", "ord"):
            stream = layout_obj.get(stream_key)
            if isinstance(stream, dict):
                for c in stream.get("chunks", []):
                    out.append(str(c["hash"]))
    return out


def pull_remote(
    repo: TalosRepository,
    remote_name: str = "origin",
    *,
    branch: str | None = None,
    lazy: bool = False,
    force: bool = False,
    merge: bool = False,
    s3_client: httpx.Client | None = None,
) -> dict[str, Any]:
    """Pull a branch from either a Rust `LocalFsRemote` or an S3/R2/MinIO/HTTP remote."""
    spec = _remote_spec(repo, remote_name)
    url = spec["url"]
    repo.check_remote_allowed(url)

    backend = _backend(url, spec=spec, client=s3_client)
    if backend is None:
        return repo.pull_local_remote(remote_name, branch=branch, lazy=lazy)
    if getattr(backend, "compare_and_swap_ref", None):
        # Native hydration can use the local chunks even for a lazy HTTP checkout.
        lazy = False

    target_branch = branch or repo.status().get("branch") or "main"
    ref_name = (
        target_branch if target_branch.startswith("refs/") else f"refs/heads/{target_branch}"
    )

    chunks_tx = chunks_skip = layouts_tx = layouts_skip = objs_tx = objs_skip = 0
    lazy_deferred = bytes_tx = bytes_dedup = 0
    pull_status = "updated"
    merge_report: dict[str, Any] | None = None

    try:
        tip = backend.get_ref(ref_name)
        if not tip:
            raise ValueError(f"Remote ref not found: {remote_name}/{target_branch}")

        visited_snaps: set[str] = set()
        queue = [tip]
        fetched_snaps: list[str] = []
        fetched_derivs: list[str] = []
        layout_lazy: dict[str, bool] = {}

        def ensure_obj(h: str) -> bytes:
            nonlocal objs_tx, objs_skip, bytes_tx, bytes_dedup
            if repo.has_raw_blob("object", h):
                raw = repo.export_raw_blob("object", h)
                objs_skip += 1
                bytes_dedup += len(raw)
                return raw
            raw = backend.get(_object_key(h))
            repo.import_raw_blob("object", h, raw)
            objs_tx += 1
            bytes_tx += len(raw)
            return raw

        while queue:
            sid = queue.pop()
            if sid in visited_snaps:
                continue
            visited_snaps.add(sid)
            snap = json.loads(ensure_obj(sid).decode("utf-8"))
            fetched_snaps.append(sid)
            for p in snap.get("parents", []):
                queue.append(str(p))

            tree = json.loads(ensure_obj(str(snap["tree_id"])).decode("utf-8"))
            for e in tree.get("entries", []):
                art = json.loads(ensure_obj(str(e["artifact_id"])).decode("utf-8"))
                ch = str(art["content_hash"])
                defer = bool(lazy and e.get("hydration") == "lazy")
                layout_lazy[ch] = layout_lazy.get(ch, True) and defer

            for did in snap.get("derivations", []):
                deriv = json.loads(ensure_obj(str(did)).decode("utf-8"))
                fetched_derivs.append(str(did))
                for aid in list(deriv.get("inputs", {}).values()) + list(
                    deriv.get("outputs", {}).values()
                ):
                    art = json.loads(ensure_obj(str(aid)).decode("utf-8"))
                    layout_lazy[str(art["content_hash"])] = False

        seen_chunks: set[str] = set()
        # Eager layouts take precedence when layouts share base or patch chunks.
        for content_hash, defer in sorted(layout_lazy.items(), key=lambda item: item[1]):
            if repo.has_raw_blob("layout", content_hash):
                raw_layout = repo.export_raw_blob("layout", content_hash)
                layouts_skip += 1
                bytes_dedup += len(raw_layout)
            else:
                raw_layout = backend.get(_layout_key(content_hash))
                repo.import_raw_blob("layout", content_hash, raw_layout)
                layouts_tx += 1
                bytes_tx += len(raw_layout)

            layout_obj = json.loads(raw_layout.decode("utf-8"))
            for ch in _layout_chunk_hashes(layout_obj):
                if ch in seen_chunks:
                    continue
                seen_chunks.add(ch)
                if defer:
                    lazy_deferred += 1
                    continue
                if repo.has_raw_blob("chunk", ch):
                    raw_c = repo.export_raw_blob("chunk", ch)
                    chunks_skip += 1
                    bytes_dedup += len(raw_c)
                else:
                    raw_c = backend.get(_chunk_key(ch))
                    repo.import_raw_blob("chunk", ch, raw_c)
                    chunks_tx += 1
                    bytes_tx += len(raw_c)

        for sid in fetched_snaps:
            repo.index_imported_snapshot(sid)
        for did in fetched_derivs:
            repo.index_imported_derivation(did)

        clean_branch = target_branch.removeprefix("refs/heads/")
        tracking_remote = "origin" if remote_name.startswith(("http://", "https://")) else remote_name
        repo.set_remote_ref(tracking_remote, clean_branch, tip)

        local_tip = repo.get_ref(f"refs/heads/{clean_branch}")
        if local_tip is None:
            repo.set_branch_ref(clean_branch, tip)
            pull_status = "created"
        elif local_tip == tip:
            pull_status = "up_to_date"
        elif repo.is_ancestor(local_tip, tip):
            st = repo.status()
            on_branch = st.get("branch") == clean_branch
            dirty = bool(st.get("staged") or st.get("modified") or st.get("deleted"))
            if on_branch and dirty and not force:
                raise RuntimeError(
                    "Working tree has uncommitted changes. Commit, clean, or pass --force to fast-forward."
                )
            repo.set_branch_ref(clean_branch, tip)
            if on_branch:
                repo.checkout(clean_branch, lazy=lazy, force=True)
            pull_status = "fast_forward"
        elif repo.is_ancestor(tip, local_tip):
            pull_status = "already_ahead"
        else:
            tracking_ref = f"{tracking_remote}/{clean_branch}"
            if merge:
                merge_report = repo.merge(tracking_ref)
                pull_status = f"merged:{merge_report['status']}"
            else:
                raise RuntimeError(
                    f"Local branch '{clean_branch}' and '{tracking_ref}' have diverged. "
                    f"Run `talos merge {tracking_ref}` (or `talos pull --merge`)."
                )
    finally:
        backend.close()

    result: dict[str, Any] = {
        "direction": "pull",
        "remote": remote_name,
        "branch": clean_branch,
        "snapshot_id": tip,
        "status": pull_status,
        "objects_transferred": objs_tx,
        "objects_skipped": objs_skip,
        "layouts_transferred": layouts_tx,
        "layouts_skipped": layouts_skip,
        "chunks_transferred": chunks_tx,
        "chunks_skipped": chunks_skip,
        "lazy_chunks_deferred": lazy_deferred,
        "bytes_transferred": bytes_tx,
        "bytes_deduplicated": bytes_dedup,
    }
    if merge_report is not None:
        result["merge_report"] = merge_report
    return result


def default_clone_dest(source_url: str) -> Path:
    parsed = urlparse(source_url)
    raw_path = parsed.path if "://" in source_url else source_url
    name = raw_path.rstrip("/").rsplit("/", 1)[-1]
    for suffix in (".talos", ".git"):
        name = name.removesuffix(suffix)
    if not name or name in {".", ".."}:
        raise ValueError(f"Could not infer destination directory from '{source_url}'; pass DEST explicitly.")
    return Path(name)


def clone_remote(
    source_url: str,
    dest: str | Path | None = None,
    *,
    branch: str | None = None,
    lazy: bool = False,
    endpoint: str | None = None,
    region: str | None = None,
    s3_client: httpx.Client | None = None,
) -> tuple[TalosRepository, dict[str, Any]]:
    """Clone a Talos repository from `file://` / path, `s3://`, or Talos HTTP remote into `dest`."""
    target_dest = Path(dest) if dest is not None else default_clone_dest(source_url)
    parsed = urlparse(source_url)

    if "://" not in source_url or parsed.scheme == "file":
        chosen = branch or "main"
        return TalosRepository.clone_local_remote(source_url, target_dest, branch=chosen, lazy=lazy)

    remote_branches: list[dict[str, str]] = []
    chosen_branch = branch
    if parsed.scheme in {"http", "https"}:
        backend = _backend(source_url, spec={"url": source_url}, client=s3_client)
        assert backend is not None
        try:
            info = backend.repo_info()
            remote_branches = list(info.get("branches") or [])
            if chosen_branch is None:
                chosen_branch = info.get("default_branch") or "main"
        finally:
            backend.close()
    else:
        chosen_branch = chosen_branch or "main"

    repo = TalosRepository.init(target_dest, offline=False)
    repo.remote_add("origin", source_url, endpoint=endpoint, region=region)
    rep = pull_remote(repo, "origin", branch=chosen_branch, lazy=lazy, s3_client=s3_client)
    for b in remote_branches:
        if b.get("name") and b.get("target"):
            repo.set_remote_ref("origin", b["name"], b["target"])
    repo.checkout(chosen_branch, lazy=lazy, force=True)
    return repo, rep
