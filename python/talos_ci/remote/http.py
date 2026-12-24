"""Talos HTTP CAS backend and CLI credentials."""

import json
from pathlib import Path
from tempfile import NamedTemporaryFile
from typing import TYPE_CHECKING
from urllib.parse import quote, urlsplit

import httpx

from talos_ci.remote.protocol import RefObservation, checked_hash, checked_ref, checked_tag
from talos_ci.server.settings import config_dir

if TYPE_CHECKING:
    from talos_ci.remote.batch_http import BatchHttp


def server_origin(url: str) -> str:
    parsed = urlsplit(url)
    if not parsed.hostname or parsed.username or parsed.password or parsed.query or parsed.fragment:
        raise ValueError("Use a Talos server URL without credentials, query, or fragment.")
    if parsed.scheme != "https" and not (
        parsed.scheme == "http" and parsed.hostname in {"localhost", "127.0.0.1", "::1"}
    ):
        raise ValueError("Talos credentials require HTTPS outside localhost.")
    return f"{parsed.scheme}://{parsed.netloc}"


def credentials(path: Path | None = None) -> dict[str, str]:
    try:
        return json.loads((path or config_dir() / "credentials").read_text())
    except FileNotFoundError:
        return {}


def _write_credentials(path: Path, saved: dict[str, str]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temp = None
    try:
        with NamedTemporaryFile(mode="w", dir=path.parent, delete=False) as handle:
            temp = Path(handle.name)
            json.dump(saved, handle)
        temp.replace(path)
    finally:
        if temp is not None:
            temp.unlink(missing_ok=True)


def save_credential(url: str, token: str) -> None:
    origin = server_origin(url)
    path = config_dir() / "credentials"
    saved = credentials(path)
    saved[origin] = token
    _write_credentials(path, saved)


def remove_credential(url: str) -> bool:
    origin = server_origin(url)
    path = config_dir() / "credentials"
    saved = credentials(path)
    if origin not in saved:
        return False
    del saved[origin]
    _write_credentials(path, saved)
    return True


class RemoteHttpError(RuntimeError):
    def __init__(self, status_code: int, detail: str, *, origin: str = "") -> None:
        self.status_code = status_code
        self.detail = detail
        self.origin = origin
        super().__init__(f"Talos server returned {status_code}: {detail}")


def response_ok(response: httpx.Response, *, origin: str = "") -> httpx.Response:
    if not response.is_success:
        try:
            detail = response.json().get("detail")
        except (ValueError, AttributeError):
            detail = None
        raise RemoteHttpError(
            response.status_code,
            str(detail or response.reason_phrase),
            origin=origin,
        )
    return response


def format_push_error(exc: RemoteHttpError, *, branch: str | None = None) -> str:
    code = exc.status_code
    detail = exc.detail
    lower = detail.lower()
    if code == 401:
        origin_hint = f" {exc.origin}" if exc.origin else " <server-url>"
        return f"Not logged in. Run `talos login{origin_hint}`."
    if code == 423 or (code == 409 and "lock" in lower):
        return detail
    if code == 409 and ("history absent" in lower or "ref changed" in lower):
        return "Remote has new commits. Run `talos pull`, then push again."
    if code == 403 and "protected" in lower:
        b = branch or "main"
        return f"Branch `{b}` is protected. Push to another branch and merge in the web UI."
    if code == 403 and "write" in lower:
        return "You have read-only access to this project."
    return str(exc)


class HttpRemoteBackend:
    _batch: "BatchHttp | None" = None

    def __init__(
        self,
        url: str,
        *,
        token: str | None = None,
        client: httpx.Client | None = None,
        **_options,
    ) -> None:
        origin = server_origin(url)
        repo = urlsplit(url).path.strip("/").removeprefix("v1/repos/")
        if not repo or "/" in repo:
            raise ValueError("Use a repo URL such as https://talos.example.com/project-name.")
        self.origin = origin
        self.repo = repo
        self.base = f"{origin}/v1/repos/{quote(repo, safe='')}"
        self.token = token or credentials().get(origin)
        if not self.token:
            raise ValueError(f"Run `talos login {origin}` first.")
        self.client = client or httpx.Client(timeout=60)
        self.owns_client = client is None

    def close(self) -> None:
        try:
            if self._batch is not None:
                self._batch.close()
        finally:
            if self.owns_client:
                self.client.close()

    def batch(self, *, required: bool = False) -> "BatchHttp | None":
        if self._batch is None or self._batch.closed:
            from talos_ci.remote.batch_http import open_batch

            self._batch = open_batch(self, required=required)
        return self._batch

    def request(self, method: str, path: str, **kwargs) -> httpx.Response:
        target = f"{self.base}/{path}" if path else self.base
        if self._batch is not None:
            kwargs["follow_redirects"] = False
        try:
            return self.client.request(
                method,
                target,
                headers={
                    "Authorization": f"Bearer {self.token}",
                },
                **kwargs,
            )
        except httpx.HTTPError as exc:
            raise RuntimeError(f"Could not reach Talos server: {exc}") from exc

    def _ok(self, response: httpx.Response) -> httpx.Response:
        return response_ok(response, origin=self.origin)

    def repo_info(self) -> dict:
        if self._batch is not None and not self._batch.closed:
            return self._batch.metadata
        return self._ok(self.request("GET", "")).json()

    def blob_path(self, key: str) -> str:
        kind, _, hash_id = key.split("/")
        return f"{kind}/{hash_id}"

    def exists(self, key: str) -> bool:
        response = self.request("HEAD", self.blob_path(key))
        return response.status_code != 404 and self._ok(response).is_success

    def get(self, key: str) -> bytes:
        response = self.request("GET", self.blob_path(key))
        if response.status_code == 404:
            raise FileNotFoundError(key)
        return self._ok(response).content

    def put(self, key: str, data: bytes) -> None:
        self._ok(self.request("PUT", self.blob_path(key), content=data))

    def missing(self, keys: list[str]) -> set[str]:
        by_hash = {key.split("/")[-1]: key for key in keys}
        hashes = list(by_hash)
        result = set()
        for offset in range(0, len(hashes), 2048):
            response = self._ok(
                self.request(
                    "POST", "chunks/missing", json={"hashes": hashes[offset : offset + 2048]}
                )
            )
            result.update(by_hash[hash_id] for hash_id in response.json()["missing"])
        return result

    def list_refs(self) -> dict[str, str]:
        return self.metadata_refs(self.repo_info())

    @staticmethod
    def metadata_refs(info: dict) -> dict[str, str]:
        refs = {}
        for prefix, entries in (("heads", info.get("branches")), ("tags", info.get("tags", []))):
            if not isinstance(entries, list) or any(
                not isinstance(row, dict) or not isinstance(row.get("name"), str) for row in entries
            ):
                raise ValueError("Invalid remote reference list.")
            for row in entries:
                name = checked_ref(f"refs/{prefix}/{row['name']}")
                if name in refs:
                    raise ValueError("Duplicate remote reference.")
                refs[name] = checked_hash(row.get("target"))
        return refs

    def ensure_tags(self) -> None:
        if "tags-v1" not in self.repo_info().get("capabilities", []):
            raise RuntimeError("Talos server does not support tag synchronization.")

    def get_tag(self, name: str) -> dict | None:
        checked_ref(f"refs/tags/{name}")
        response = self.request("GET", "tags", params={"name": name})
        return None if response.status_code == 404 else checked_tag(self._ok(response).json(), name)

    def publish_tag(self, tag: dict) -> None:
        expected = checked_tag(tag, tag["name"])
        response = self._ok(self.request("PUT", "tags", json=expected))
        if self._batch is not None and response.json() != expected:
            raise ValueError("Invalid tag acknowledgment.")

    def get_ref(self, ref_name: str) -> str | None:
        checked_ref(ref_name)
        response = self.request("GET", "refs", params={"branch": ref_name})
        return (
            None
            if response.status_code == 404
            else checked_hash(self._ok(response).json()["target"])
        )

    def observe_ref(self, ref_name: str) -> RefObservation:
        return RefObservation(self.get_ref(ref_name))

    def ensure_force_with_lease(self) -> None:
        if "force-with-lease-v1" not in self.repo_info().get("capabilities", []):
            raise RuntimeError("Talos server does not support force-with-lease.")

    def publish_ref(
        self,
        ref_name: str,
        observed: RefObservation,
        target: str,
        *,
        force: bool = False,
    ) -> None:
        payload = {
            "branch": checked_ref(ref_name),
            "expected_old": observed.tip,
            "new": checked_hash(target),
        }
        if force:
            payload["force_with_lease"] = True
        response = self._ok(self.request("PUT", "refs", json=payload))
        if self._batch is not None and response.json() != {"target": target}:
            raise ValueError("Invalid branch acknowledgment.")

    def compare_and_swap_ref(
        self, ref_name: str, expected_old: str | None, target_hex: str
    ) -> None:
        self.publish_ref(ref_name, RefObservation(expected_old), target_hex)
