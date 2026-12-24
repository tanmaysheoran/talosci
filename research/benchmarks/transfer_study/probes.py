from __future__ import annotations

import json
import re
import shutil

from .corpus import attributes
from .custody import StudyError
from .remote_flow import overwrite_copy

REPEATS = 10
LOCKED = "part.bin"
OWNER = "bench"
INTERFACES = {
    "talos": "hosted HTTP lock API through curl; the talos lock command is local only",
    "git-lfs": "git lfs lock, locks and unlock commands",
}
LFS_DENIAL = (
    re.compile(rf"^\* {re.escape(LOCKED)} - {OWNER}(?=\s|$)", re.MULTILINE),
    re.compile(r"^Cannot update locked files\.\s*$", re.MULTILINE),
)


def talos_denied(record: dict, output: str) -> bool:
    statuses = (record.get("requests") or {}).get("statuses", {})
    named = f"error: {LOCKED} is locked by {OWNER}." in " ".join(output.split())
    return named and statuses.get("423", 0) > 0


def lfs_denied(_record: dict, output: str) -> bool:
    return all(pattern.search(output) for pattern in LFS_DENIAL)


def startup_unit(unit) -> list[str]:
    root = unit.dir / "empty"
    root.mkdir()
    unit.system.init(root)
    for sample in range(1, REPEATS + 1):
        unit.op("startup.version", unit.system.version(root), sample=sample, output=bool)
        unit.op("startup.status", unit.system.status(root), sample=sample)
    return []


def _talos_commands(unit, name: str, root) -> dict:
    curl = shutil.which("curl")
    if curl is None:
        raise StudyError("hosted Talos lock measurements need curl")
    config = unit.dir / "curl.conf"
    config.touch(mode=0o600)
    token = unit.service.tokens["bench"]
    config.write_text(f'header = "Authorization: Bearer {token}"\n')
    base = [curl, "-q", "-sS", "--fail-with-body", "-K", str(config)]
    url = f"{unit.service.origin}/api/repos/{name}/locks"
    body = json.dumps({"path": LOCKED, "reason": "study"})
    create = ["-H", "Content-Type: application/json", "-d", body, url]
    return {
        "acquire": [unit.system.cmd(*base, "-X", "POST", *create, cwd=root)],
        "list": [unit.system.cmd(*base, url, cwd=root)],
        "release": [unit.system.cmd(*base, "-X", "DELETE", f"{url}?path={LOCKED}", cwd=root)],
    }


def _lfs_commands(unit, root) -> dict:
    lfs = [unit.system.executable, "lfs"]
    return {
        "acquire": [unit.system.cmd(*lfs, "lock", LOCKED, cwd=root)],
        "list": [unit.system.cmd(*lfs, "locks", cwd=root)],
        "release": [unit.system.cmd(*lfs, "unlock", LOCKED, cwd=root)],
    }


def lock_unit(unit) -> list[str]:
    unit.transport = "http"
    if unit.arm.system == "git":
        unit.skip("lock.acquire", "plain Git has no path locks")
        return []
    service = unit.start_service((OWNER, "other"))
    peer_system = unit.client("home-other")
    peer_system.setup(service.origin, ("other", service.tokens["other"]))
    name = f"locks-{unit.arm.name}-t{unit.spec['trial']}"
    url = service.create_repo(name)
    unit.note("peer_role", role=service.grant(name, "other"))
    origin, peer = unit.dir / "origin", unit.dir / "peer"
    origin.mkdir()
    unit.system.init(origin)
    (origin / ".gitattributes").write_bytes(attributes({"lfs_extensions": ["bin"]}))
    (origin / LOCKED).write_bytes(bytes(range(256)) * 1024)
    (origin / "readme.txt").write_text("lock study\n")
    unit.system.add_remote(origin, url)
    unit.setup(unit.system.add(origin))
    unit.setup(unit.system.commit(origin, "Lockable part"))
    unit.setup(unit.system.push(origin, "main"))
    unit.setup(peer_system.clone(url, peer, "default"))
    talos = unit.arm.system == "talos"
    actions = _talos_commands(unit, name, origin) if talos else _lfs_commands(unit, origin)
    interface = {"interface": INTERFACES[unit.arm.system]}
    denied = talos_denied if talos else lfs_denied

    def names_path(output: str) -> bool:
        return LOCKED in output

    def push(label: str, salt: bytes, required: bool, enforcement: str) -> str:
        if salt:
            overwrite_copy(peer / LOCKED, salt)
            unit.setup(peer_system.add(peer))
            unit.setup(peer_system.commit(peer, label))
        contract = {"enforcement": enforcement}
        commands = peer_system.push(peer, "main")
        checks = {"rejects": required, "denied": denied} if salt else {}
        return unit.op(label, commands, contract=contract, **checks).get("outcome", "accepted")

    unit.op("lock.acquire", actions["acquire"], output=names_path, contract=interface)
    unit.op("lock.list", actions["list"], output=names_path, contract=interface)
    if talos:
        push("lock.push_default", b"default", True, "server")
    elif push("lock.push_default", b"default", False, "advisory") == "accepted":
        lfs_url = f"{url}/info/lfs"
        key = f"lfs.{lfs_url}.locksverify"
        peer_system.sh(peer_system.executable, "config", key, "true", cwd=peer)
        push("lock.push_verified", b"verified", True, "client pre-push hook")
    unit.op("lock.release", actions["release"], contract=interface)
    push("lock.allowed_push", b"", False, "released")
    return []
