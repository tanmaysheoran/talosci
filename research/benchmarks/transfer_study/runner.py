from __future__ import annotations

import os
import platform
import random
import secrets
import shutil
import sys
import time
from dataclasses import asdict
from pathlib import Path

from .corpus import all_trees, guard, load_prepared, needed_blobs
from .custody import (
    JOURNAL,
    MANIFEST,
    PACKAGE,
    SEAL,
    SOURCE_TREE,
    Journal,
    Redactor,
    StudyError,
    Workspace,
    check_run_id,
    digest,
    file_sha256,
    load_run,
    plain_path,
    regular_sha256,
    seal_run,
    separate_roots,
    single_writer,
    write_json_once,
)
from .measure import check_timeout, controls
from .systems import Arm, adapters
from .verdict import THRESHOLDS
from .workflow import Context, Unit

KINDS = ("workflow", "startup", "locks")
CONTROLS = "controls"
MARGIN = {"fixture": 256 << 20, "corpus": 2 << 30}
VOLATILE = {"tmpfs", "ramfs"}


def filesystem(path: Path) -> dict:
    best = ("", "unknown", "unknown")
    for line in Path("/proc/self/mounts").read_text().splitlines():
        device, mount, kind = line.split()[:3]
        mount = os.fsdecode(mount.encode().decode("unicode_escape").encode("latin-1"))
        if (path == Path(mount) or Path(mount) in path.parents) and len(mount) >= len(best[0]):
            best = (mount, kind, device)
    block = Path("/sys/class/block") / Path(best[2]).name
    disk = block.resolve().parent if (block / "partition").exists() else block
    details = {}
    for key, name in (("model", "device/model"), ("rotational", "queue/rotational")):
        try:
            details[key] = (disk / name).read_text().strip()
        except OSError:
            details[key] = None
    return {"type": best[1], **details}


def memory(key: str) -> int:
    for line in Path("/proc/meminfo").read_text().splitlines():
        if line.startswith(f"{key}:"):
            return int(line.split()[1]) * 1024
    raise StudyError(f"/proc/meminfo has no {key}")


def host_facts(work: Path) -> dict:
    lines = Path("/proc/cpuinfo").read_text().splitlines()
    names = [line.split(":", 1)[1].strip() for line in lines if line.startswith("model name")]
    return {
        "cpu": names[0] if names else platform.machine(),
        "logical_cpus": os.cpu_count(),
        "usable_cpus": len(os.sched_getaffinity(0)),
        "memory_bytes": memory("MemTotal"),
        "kernel": platform.release(),
        "work_filesystem": filesystem(work),
    }


def root_identity(path: Path) -> str:
    info = path.stat()
    return digest({"device": info.st_dev, "inode": info.st_ino})


def headroom(prepared: dict, *, copied: bool) -> dict:
    sizes = [entry["bytes"] for entry in needed_blobs(prepared).values()]
    tree = max(sum(entry["bytes"] for entry in files.values()) for files in all_trees(prepared))
    stores, biggest = 3 * sum(sizes), max(sizes)
    return {
        "origin_remote_and_clone_stores": stores,
        "worktrees": tree * (2 if copied else 1),
        "reconstruction_scratch": 2 * biggest,
        "margin": MARGIN[prepared["label"]],
        "needed_bytes": stores
        + tree * (2 if copied else 1)
        + 2 * biggest
        + MARGIN[prepared["label"]],
    }


def preflight(prepared_path: Path, prepared: dict, work: Path) -> dict:
    copied = prepared_path.stat().st_dev != work.stat().st_dev
    needs = headroom(prepared, copied=copied)
    free, available = shutil.disk_usage(work).free, memory("MemAvailable")
    problems = []
    if free < needs["needed_bytes"]:
        problems.append(f"insufficient disk: {free} bytes free, {needs['needed_bytes']} needed")
    if available < prepared["memory_floor_bytes"]:
        floor = prepared["memory_floor_bytes"]
        problems.append(f"insufficient memory: {available} bytes available, {floor} needed")
    kind = filesystem(work)["type"]
    if prepared["label"] == "corpus":
        inputs = filesystem(prepared_path / "blobs")["type"]
        for name, found in (("work root", kind), ("prepared input", inputs)):
            if found in VOLATILE:
                problems.append(f"the {name} is on {found}; a corpus needs a real disk")
    return {
        "ok": not problems,
        "problems": problems,
        "free_bytes": free,
        "memory_available_bytes": available,
        "headroom": needs,
        "filesystem": kind,
    }


def harness_digest() -> str:
    sources = sorted((*PACKAGE.glob("*.py"), PACKAGE / "datasets.json"))
    return digest({path.name: file_sha256(path) for path in sources})


def schedule(arms: list[Arm], kinds: tuple[str, ...], trials: int, seed: int) -> list[dict]:
    rng = random.Random(seed)
    units = []
    for trial in range(1, trials + 1):
        for kind in kinds:
            order = [arm.name for arm in arms]
            rng.shuffle(order)
            units += [
                {"id": f"{kind}-{name}-t{trial}", "kind": kind, "arm": name, "trial": trial}
                for name in order
            ]
    return units


def build_plan(prepared: dict, arms: list[Arm], options, work: Path) -> dict:
    if len({arm.name for arm in arms}) != len(arms) or not arms:
        raise StudyError("name at least one arm, with distinct names")
    units = list(options.units)
    if not units or len(set(units)) != len(units) or not set(units) <= set(KINDS):
        raise StudyError("name each unit kind at most once")
    if options.trials < 1:
        raise StudyError("the number of trials must be positive")
    check_timeout(options.timeout)
    transports = list(dict.fromkeys(options.transport))
    return {
        "dataset": {key: prepared[key] for key in ("name", "label", "license", "inputs_digest")},
        "arms": [asdict(arm) | {"executable": Path(arm.executable).name} for arm in arms],
        "builds": {arm.name: adapters()[arm.system].build(arm.executable) for arm in arms},
        "harness": harness_digest(),
        "transports": transports,
        "kinds": units,
        "limits": {"timeout_s": options.timeout, "cache": options.cache, "wire": options.wire},
        "profile": "filesystem and loopback HTTP" if "http" in transports else "filesystem",
        "session": options.session,
        "seed": options.seed,
        "trials": options.trials,
        "schedule": schedule(arms, tuple(units), options.trials, options.seed),
        "thresholds": THRESHOLDS,
        "host": host_facts(work),
        "work_root": root_identity(work),
        "python": platform.python_version(),
    }


def redactor(paths: dict[str, Path], arms: list[Arm]) -> Redactor:
    hidden = Redactor()
    hidden.add(Path.home(), "~")
    hidden.add(SOURCE_TREE, "<source>")
    hidden.add(sys.prefix, "<harness-env>")
    for arm in arms:
        if arm.system == "talos":
            hidden.add(Path(arm.executable).parent.parent, f"<{arm.name}-env>")
    for name, path in paths.items():
        hidden.add(path, f"<{name}>")
    return hidden


def _roots(options) -> tuple[Path, Path, Path]:
    roots = {"inputs": options.prepared, "work": options.work, "results": options.results}
    protected = {"source tree": SOURCE_TREE}
    for index, path in enumerate(options.protect or []):
        protected[f"path {index + 1}"] = path
    checked = separate_roots(roots, protected)
    if options.resume is None:
        for name in ("work", "results"):
            checked[name].mkdir(mode=0o700, parents=True, exist_ok=True)
    return checked["inputs"], checked["work"], checked["results"]


def run(options, arms: list[Arm]) -> tuple[Path, dict]:
    resumed = options.resume is not None
    if resumed:
        check_run_id(options.resume)
    prepared_path, work, results = _roots(options)
    directory = plain_path(results / options.resume) if resumed else None
    if resumed and not directory.is_dir():
        raise StudyError(f"there is no run {options.resume} in the results root")
    prepared = load_prepared(prepared_path)
    guard(prepared_path, prepared)
    plan = build_plan(prepared, arms, options, work)
    if directory is None:
        stamp = time.strftime("%Y%m%dT%H%M%S", time.gmtime())
        directory = results / f"{stamp}-{digest(plan)[:12]}-{secrets.token_hex(3)}"
        directory.mkdir(mode=0o700)
    with single_writer(directory):
        manifest = _resumable(directory, plan) if resumed else _start(directory, plan)
        journal = Journal(directory / JOURNAL, manifest["run_id"])
        workspace = Workspace(work, manifest["run_id"])
        if resumed:
            _recover(journal, workspace, plan)
        else:
            workspace.create()
        statuses = _finish(prepared_path, prepared, plan, arms, workspace, journal)
    return directory, statuses


def _start(directory: Path, plan: dict) -> dict:
    manifest = {
        "schema": "talos-transfer-run/1",
        "run_id": directory.name,
        "created": time.time(),
        "clock_resolution_s": time.get_clock_info("monotonic").resolution,
        "plan": plan,
        "plan_digest": digest(plan),
    }
    write_json_once(directory / MANIFEST, manifest)
    return manifest


def _finish(
    prepared_path: Path,
    prepared: dict,
    plan: dict,
    arms: list[Arm],
    workspace: Workspace,
    journal: Journal,
) -> dict:
    directory, work = journal.path.parent, workspace.parent
    paths = {"work": workspace.root, "inputs": prepared_path, "results": directory}
    context = Context(
        prepared_path=prepared_path,
        prepared=prepared,
        plan=plan,
        arms={arm.name: arm for arm in arms},
        workspace=workspace,
        journal=journal,
        results=directory,
        redactor=redactor(paths, arms),
    )
    context.attachments.update(
        {path.name: regular_sha256(path) for path in sorted(directory.glob("*-server.log"))}
    )
    started = {record["unit"] for record in journal.records if record["type"] == "unit_start"}
    pending = [spec for spec in plan["schedule"] if spec["id"] not in started]
    if pending:
        area = workspace.unit(CONTROLS)
        journal.append({"type": "controls", **controls(area)})
        workspace.remove(area)
    for spec in pending:
        _execute(context, spec, work)
    workspace.close()
    seal_run(directory, journal, context.attachments)
    return {r["unit"]: r["status"] for r in journal.records if r["type"] == "unit_end"}


def _execute(context: Context, spec: dict, work: Path) -> None:
    identity = {"unit": spec["id"], "arm": spec["arm"], "trial": spec["trial"]}
    arm = context.arms[spec["arm"]]
    ready = preflight(context.prepared_path, context.prepared, work)
    if adapters()[arm.system].build(arm.executable) != context.plan["builds"][arm.name]:
        ready["ok"] = False
        ready["problems"].append(f"the {arm.name} build changed after planning")
    context.journal.append({"type": "preflight", **identity, **ready})
    if not ready["ok"]:
        blocked = {"kind": spec["kind"], "status": "blocked", "problems": ready["problems"]}
        context.journal.append({"type": "unit_start", **identity, "kind": spec["kind"]})
        context.journal.append({"type": "unit_end", **identity, **blocked})
        return
    Unit(context, spec).run()


def _resumable(directory: Path, plan: dict) -> dict:
    if os.path.lexists(directory / SEAL):
        raise StudyError("this run is sealed; start a new run")
    manifest, _ = load_run(directory, sealed=False)
    recorded = manifest["plan"]
    changed = sorted(
        key for key in recorded.keys() | plan.keys() if recorded.get(key) != plan.get(key)
    )
    if changed:
        raise StudyError(f"cannot resume: {', '.join(changed)} changed since the run was planned")
    return manifest


def occupants(root: Path) -> list[int]:
    found = [int(name) for name in os.listdir("/proc") if name.isdigit()]
    return sorted(pid for pid in found if pid != os.getpid() and _occupies(pid, root))


def _occupies(pid: int, root: Path) -> bool:
    process, base = Path(f"/proc/{pid}"), os.fsencode(root)
    try:
        links = [process / "cwd", *(process / "fd").iterdir()]
    except OSError:
        return False
    targets = []
    for link in links:
        try:
            targets.append(os.fsencode(os.readlink(link)))
        except OSError:
            continue
    return any(target == base or target.startswith(base + b"/") for target in targets)


def _recover(journal: Journal, workspace: Workspace, plan: dict) -> None:
    if pids := occupants(workspace.root):
        raise StudyError(f"processes {pids} still use the workspace of the interrupted run")
    recognized = {CONTROLS, *(spec["id"] for spec in plan["schedule"])}
    workspace.adopt(recognized)
    ended = {record["unit"] for record in journal.records if record["type"] == "unit_end"}
    for record in list(journal.records):
        if record["type"] == "unit_start" and record["unit"] not in ended:
            keys = ("unit", "arm", "trial", "kind")
            closing = {"type": "unit_end", "status": "interrupted", "problems": ["interrupted"]}
            journal.append({**{key: record[key] for key in keys}, **closing})
    for name in sorted(recognized):
        workspace.reclaim(name)
