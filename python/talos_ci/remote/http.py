"""Talos HTTP CAS backend and CLI credentials."""

import json
from pathlib import Path
from tempfile import NamedTemporaryFile
from urllib.parse import quote, urlsplit

import httpx

from talos_ci.server.settings import config_dir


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


def save_credential(url: str, token: str) -> None:
    origin = server_origin(url)
    path = config_dir() / "credentials"
    saved = credentials(path)
    saved[origin] = token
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


def response_ok(response: httpx.Response) -> httpx.Response:
    if not response.is_success:
        try:
            detail = response.json().get("detail")
        except (ValueError, AttributeError):
            detail = None
        raise RuntimeError(f"Talos server returned {response.status_code}: {detail or response.reason_phrase}")
    return response


class HttpRemoteBackend:
    def __init__(
        self, url: str, *, token: str | None = None, client: httpx.Client | None = None, **_options,
    ) -> None:
        origin = server_origin(url)
        repo = urlsplit(url).path.strip("/").removeprefix("v1/repos/")
        if not repo or "/" in repo:
            raise ValueError("Use a repo URL such as https://talos.example.com/project-name.")
        self.base = f"{origin}/v1/repos/{quote(repo, safe='')}"
        self.token = token or credentials().get(origin)
        if not self.token:
            raise ValueError(f"Run `talos login {origin}` first.")
        self.client = client or httpx.Client(timeout=60)
        self.owns_client = client is None

    def close(self) -> None:
        if self.owns_client:
            self.client.close()

    def request(self, method: str, path: str, **kwargs) -> httpx.Response:
        try:
            return self.client.request(method, f"{self.base}/{path}", headers={
                "Authorization": f"Bearer {self.token}",
            }, **kwargs)
        except httpx.HTTPError as exc:
            raise RuntimeError(f"Could not reach Talos server: {exc}") from exc

    def blob_path(self, key: str) -> str:
        kind, _, hash_id = key.split("/")
        return f"{kind}/{hash_id}"

    def exists(self, key: str) -> bool:
        response = self.request("HEAD", self.blob_path(key))
        return response.status_code != 404 and response_ok(response).is_success

    def get(self, key: str) -> bytes:
        response = self.request("GET", self.blob_path(key))
        if response.status_code == 404:
            raise FileNotFoundError(key)
        return response_ok(response).content

    def put(self, key: str, data: bytes) -> None:
        response_ok(self.request("PUT", self.blob_path(key), content=data))

    def missing(self, keys: list[str]) -> set[str]:
        by_hash = {key.split("/")[-1]: key for key in keys}
        hashes = list(by_hash)
        result = set()
        for offset in range(0, len(hashes), 2048):
            response = response_ok(self.request("POST", "chunks/missing", json={"hashes": hashes[offset:offset + 2048]}))
            result.update(by_hash[hash_id] for hash_id in response.json()["missing"])
        return result

    def get_ref(self, ref_name: str) -> str | None:
        response = self.request("GET", "refs", params={"branch": ref_name})
        return None if response.status_code == 404 else response_ok(response).json()["target"]

    def compare_and_swap_ref(self, ref_name: str, expected_old: str | None, target_hex: str) -> None:
        response_ok(self.request("PUT", "refs", json={
            "branch": ref_name, "expected_old": expected_old, "new": target_hex,
        }))

    def put_ref(self, ref_name: str, target_hex: str) -> None:
        self.compare_and_swap_ref(ref_name, self.get_ref(ref_name), target_hex)
