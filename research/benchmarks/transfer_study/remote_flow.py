from __future__ import annotations

import hashlib
import os
import shutil
from pathlib import Path

from .custody import StudyError
from .servers import api
from .trees import clone_usage, in_subset, usage

EDIT_BYTES = 4096
EDIT_SEED = b"talosci git lfs benchmark edit"


def overwrite_copy(path: Path, salt: bytes = b"") -> int:
    payload = (hashlib.sha256(EDIT_SEED + salt).digest() * 128)[:EDIT_BYTES]
    size = path.stat().st_size
    offset = max(0, size // 2 - EDIT_BYTES // 2)
    temporary = path.with_name(path.name + ".benchmark-edit")
    with path.open("rb") as source, temporary.open("xb") as copy:
        shutil.copyfileobj(source, copy, 1 << 20)
    shutil.copymode(path, temporary)
    os.chmod(temporary, temporary.stat().st_mode | 0o200)
    with temporary.open("r+b") as stream:
        stream.seek(offset)
        stream.write(payload[: max(0, min(EDIT_BYTES, size - offset))])
    os.replace(temporary, path)
    return offset


def largest(files: dict[str, dict]) -> str:
    candidates = (path for path in files if path != ".gitattributes")
    return max(candidates, key=lambda path: (files[path]["bytes"], path))


def inodes(roots) -> set[tuple[int, int]]:
    found = set()
    for root in roots:
        for parent, _, names in os.walk(root):
            for name in names:
                info = os.lstat(os.path.join(parent, name))
                found.add((info.st_dev, info.st_ino))
    return found


class Remote:
    def __init__(self, unit, origin: Path) -> None:
        self.unit = unit
        self.origin = origin
        self.tips: dict[str, str] = {}
        self.lineages: dict[str, dict] = {}
        self.name = f"{unit.prepared['name']}-{unit.arm.name}-t{unit.spec['trial']}"
        if unit.transport == "http":
            service = unit.start_service()
            self.url = service.create_repo(self.name)
            self.roots = service.roots(self.name)
            self.capabilities = service.capabilities(self.name)
        else:
            path = unit.dir / "remote"
            self.url = unit.system.create_fs_remote(path)
            self.roots = [path]
            self.capabilities = ["filesystem"]
        unit.note("capabilities", advertised=self.capabilities)

    @property
    def hosted_talos(self) -> bool:
        return self.unit.transport == "http" and self.unit.system.name == "talos"

    def tip(self, clone: Path, branch: str) -> str:
        system, service = self.unit.system, self.unit.service
        if self.hosted_talos:
            url = f"{service.direct}/v1/repos/{self.name}/refs?branch=refs/heads/{branch}"
            return api("GET", url, token=service.tokens["bench"])["target"]
        if system.name == "talos":
            return (self.roots[0] / "refs/heads" / branch).read_text().strip()
        reference = f"refs/heads/{branch}"
        listing = system.sh(system.executable, "ls-remote", "origin", reference, cwd=clone)
        return listing.partition("\t")[0]

    def published(self, clone: Path, branch: str, expected: str):
        def check() -> str:
            found = self.tip(clone, branch)
            if found != expected:
                raise StudyError(f"the remote {branch} tip differs from the pushed revision")
            self.tips[branch] = found
            return found

        return check

    def lineage(self, commit: str) -> dict:
        if commit not in self.lineages:
            self.lineages[commit] = self.unit.system.ancestry(self.origin, commit)
        return self.lineages[commit]

    def coverage(self, clone: Path, commit: str, branch: str | None, *, shallow=False) -> dict:
        system, state = self.unit.system, self.unit.system.position(clone)
        if (state["head"], state["branch"]) != (commit, branch):
            raise StudyError(f"HEAD is not at the expected {branch or 'detached'} revision")
        refs = state["refs"]
        if wrong := sorted(name for name in refs if refs[name] != self.tips.get(name)):
            raise StudyError(f"remote branches have unexpected targets: {wrong}")
        if "main" not in refs:
            raise StudyError("the clone does not record the remote main branch")
        for tip in dict.fromkeys((refs["main"], commit)):
            found = system.ancestry(clone, tip)
            complete = found.keys() == {tip} if shallow else found == self.lineage(tip)
            if not complete:
                raise StudyError("the reachable history differs from the published history")
        return {"commits": len(found), "refs": sorted(refs), "head": branch or "detached"}

    def delete_branch(self, clone: Path, branch: str) -> None:
        self.tips.pop(branch, None)
        if self.hosted_talos:
            self.unit.service.delete_branch(self.name, branch)
        else:
            self.unit.system.delete_fs_branch(clone, self.roots[0], branch)


def remote_flow(unit, origin: Path) -> None:
    remote = Remote(unit, origin)
    try:
        _flow(unit, origin, remote)
    finally:
        for path in (*unit.dir.glob("clone-*"), unit.dir / "remote"):
            if path.exists():
                shutil.rmtree(path)


def _flow(unit, origin: Path, remote: Remote) -> None:
    system, revisions, ids = unit.system, unit.prepared["revisions"], unit.ids
    last = len(revisions)
    initial = last - 1 if last > 1 else last

    def push(name: str, root: Path, branch: str, revision, tip: str) -> None:
        unit.op(
            name,
            system.push(root, branch),
            roots=(root, *remote.roots),
            revision=revision,
            publishes=remote.published(root, branch, tip),
            contract={"payloads": "all_history"},
        )

    system.remove_remote(origin)
    system.add_remote(origin, remote.url)
    system.set_tip(origin, ids[initial - 1])
    push("push.initial", origin, "main", initial, ids[initial - 1])
    if other := (unit.prepared["topology"] or {}).get("unrelated"):
        branch = other["branch"]
        push("push.branch", origin, branch, None, system.branch_tip(origin, branch))
    if unit.transport == "fs":
        shared = len(inodes([origin / system.meta]) & inodes(remote.roots))
        unit.note("hard_links", between="origin and remote", shared_files=shared)
    unit.footprint("remote", "initial", usage(remote.roots))

    clone = unit.dir / "clone-default"
    restore(unit, remote, "clone.default", clone, initial, "default")
    system.configure_clone(clone)
    system.set_tip(origin, ids[-1])
    if initial != last:
        push("push.incremental", origin, "main", last, ids[-1])
        unit.footprint("remote", "incremental", usage(remote.roots))
        pulled = {"payloads": system.payloads("default")}
        _move(unit, remote, clone, "pull.incremental", system.pull(clone, "main"), last, **pulled)
        _move(unit, remote, clone, "switch.first", system.checkout(clone, ids[0]), 1, None)
        _move(unit, remote, clone, "switch.back", system.checkout(clone, "main"), last)

    def unchanged() -> dict:
        return {**remote.coverage(clone, ids[-1], "main"), **system.upkeep()["fetch"]}

    unit.op("fetch.noop", system.fetch(clone), roots=(clone, *remote.roots), contract=unchanged)
    unit.footprint("clone.default", "final", clone_usage(clone, system.meta))
    _edit(unit, remote, clone, push)
    shutil.rmtree(clone)
    _fresh_clones(unit, remote, last)


def _move(
    unit, remote, clone: Path, name: str, commands, revision: int, branch="main", **shown
) -> None:
    state = unit.prepared["revisions"][revision - 1]
    files, commit = state["files"], unit.ids[revision - 1]

    def contract() -> dict:
        restored = {"files": len(files), "bytes": state["bytes"]}
        return {**remote.coverage(clone, commit, branch), **restored, **shown}

    unit.op(
        name,
        commands,
        roots=(clone, *remote.roots),
        revision=revision,
        restores=(clone, files, {}),
        contract=contract,
    )


def _edit(unit, remote: Remote, clone: Path, push) -> None:
    system, files = unit.system, unit.prepared["revisions"][-1]["files"]
    target = largest(files)
    system.start_branch(clone, "edit", "main")
    offset = overwrite_copy(clone / target)
    size = files[target]["bytes"]
    unit.note("edit_probe", path=target, offset=offset, bytes=EDIT_BYTES, file_bytes=size)
    roots = (clone, *remote.roots)

    def reported(output: str) -> bool:
        return system.reports_change(output, target)

    unit.op("edit.status", system.status(clone), roots=roots, output=reported)
    unit.op("edit.add", system.add(clone), roots=roots)
    message = "Overwrite 4 KiB in the largest file"
    unit.op("edit.commit", system.commit(clone, message), roots=roots)
    push("edit.push", clone, "edit", None, system.head(clone))
    unit.footprint("remote", "edit", usage(remote.roots))
    remote.delete_branch(clone, "edit")


def restore(unit, remote: Remote, name: str, dest: Path, revision: int, mode: str) -> None:
    system = unit.system
    command_mode, coverage = {
        "default": ("default", "default"),
        "full_history": ("full_history", "full"),
        "shallow": ("shallow", "shallow"),
        "partial": ("partial", "none"),
    }[mode]
    options = {"subset": [], "pointers": system.lfs} if mode == "partial" else {}

    def contract() -> dict:
        found = remote.coverage(dest, unit.ids[revision - 1], "main", shallow=mode == "shallow")
        return {**found, "payloads": system.payloads(coverage)}

    unit.op(
        name,
        system.clone(remote.url, dest, command_mode),
        roots=remote.roots,
        revision=revision,
        restores=(dest, unit.prepared["revisions"][revision - 1]["files"], options),
        contract=contract,
    )
    unit.footprint(name, "clone", clone_usage(dest, system.meta))


def _fresh_clones(unit, remote: Remote, last: int) -> None:
    system, files = unit.system, unit.prepared["revisions"][-1]["files"]
    subset = unit.prepared["subset"]
    for mode in ("full_history", "shallow", "partial"):
        name, dest = f"clone.{mode}", unit.dir / f"clone-{mode}"
        if mode == "partial" and not subset:
            for step in (name, "partial.materialize"):
                unit.skip(step, "the dataset has no partial-access subset", revision=last)
            continue
        missing = system.unsupported(mode, unit.transport, remote.capabilities)
        if missing is not None:
            unit.skip(name, "the server does not advertise this mode", missing, last)
            if mode == "partial":
                reason = "no filtered clone to materialize"
                unit.skip("partial.materialize", reason, missing, last)
            continue
        restore(unit, remote, name, dest, last, mode)
        if mode == "partial":
            paths = sorted(path for path in files if in_subset(path, subset))
            unit.op(
                "partial.materialize",
                system.materialize(dest, paths, subset),
                roots=(dest, *remote.roots),
                revision=last,
                restores=(dest, files, {"subset": subset, "pointers": system.lfs}),
                contract={"payloads": "selected", "paths": len(paths)},
            )
            unit.footprint(name, "materialized", clone_usage(dest, system.meta))
        shutil.rmtree(dest)
