from __future__ import annotations

import json
from importlib.metadata import entry_points
from typing import TYPE_CHECKING
from urllib.parse import urlsplit

import httpx

from talos_ci.remote.http import HttpRemoteBackend, RemoteHttpError
from talos_ci.remote.protocol import checked_hash, checked_ref

if TYPE_CHECKING:
    from talos_ci.vcs import TalosRepository

_HOSTED = "talos_ci.remote.http:HttpRemoteBackend"
_BUILT_IN = {
    "file": "talos_ci.remote.s3:native_file_backend",
    "ssh": None,
    "http": _HOSTED,
    "https": _HOSTED,
}


def _supported_scheme(url: str) -> str:
    scheme = urlsplit(url).scheme if "://" in url else "file"
    registered = [
        entry.value for entry in entry_points(group="talos_ci.remote_backends", name=scheme)
    ]
    if (
        scheme not in _BUILT_IN
        or len(registered) > 1
        or any(value != _BUILT_IN[scheme] for value in registered)
    ):
        raise ValueError(f"--check-tip does not support this '{scheme}' remote; use talos fetch.")
    return scheme


def _observe_hosted(url: str, ref_name: str, client) -> str:
    backend = HttpRemoteBackend(url, client=client)
    try:
        with backend.client.stream(
            "GET",
            f"{backend.base}/refs",
            params={"branch": ref_name},
            headers={"Authorization": f"Bearer {backend.token}", "Accept-Encoding": "identity"},
            follow_redirects=False,
        ) as response:
            if response.status_code != 200:
                raise RemoteHttpError(
                    response.status_code, "Branch lookup failed.", origin=backend.origin
                )
            if response.headers.get("content-encoding", "identity").lower() != "identity":
                raise RuntimeError("Unexpected encoding for a branch lookup.")
            body = bytearray()
            for part in response.iter_bytes():
                if len(body) + len(part) > 16 * 1024:
                    raise RuntimeError("Branch lookup response is too large.")
                body.extend(part)
        try:
            payload = json.loads(body)
        except (ValueError, RecursionError):
            payload = None
        if not isinstance(payload, dict) or "target" not in payload:
            raise RuntimeError("Talos server returned an invalid ref response.")
        return checked_hash(payload["target"])
    except httpx.HTTPError as exc:
        raise RuntimeError("Could not read the remote branch.") from exc
    finally:
        backend.close()


def check_tip(repo: TalosRepository, remote: str, branch: str, *, client=None) -> dict:
    remotes = repo.remote_list()
    if "://" in remote or remote not in remotes:
        raise ValueError(f"Unknown remote '{remote}'. --check-tip needs a configured remote name.")
    url = remotes[remote]["url"]
    ref_name = checked_ref(f"refs/heads/{branch.removeprefix('refs/heads/')}")
    branch = ref_name.removeprefix("refs/heads/")
    repo.check_remote_allowed(url)
    if _supported_scheme(url) in {"file", "ssh"}:
        return json.loads(repo._native._observe_remote_tip_json(remote, branch))
    expected = repo.get_ref(f"refs/remotes/{remote}/{branch}")
    observed = _observe_hosted(url, ref_name, client)
    return json.loads(
        repo._native._compare_remote_tip_json(remote, url, branch, expected, observed)
    )
