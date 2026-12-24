from __future__ import annotations

import hashlib
import json
import os
import shutil
import stat
import subprocess
import tempfile
from itertools import pairwise
from pathlib import Path

from .custody import PACKAGE, StudyError, digest, plain_path, write_json_once
from .trees import (
    ATTRIBUTES,
    EXECUTABLE,
    REGULAR,
    blob_name,
    check_path,
    check_topology,
    check_tree,
    content_digest,
    exclusions,
    identity,
)

SCHEMA = "talos-transfer-inputs/1"
PINS = PACKAGE / "datasets.json"
MANIFEST = "prepared.json"
MALFORMED = (AttributeError, KeyError, TypeError, ValueError)
BLOCK = 1 << 20
SPACE_MARGIN = 256 << 20
CARRIED = ("title", "kind", "license", "source_url", "lfs_extensions", "lfs_paths", "subset")


def load_pins() -> dict:
    return json.loads(PINS.read_text())["datasets"]


def case_insensitive(extension: str) -> str:
    return "*." + "".join(f"[{c.lower()}{c.upper()}]" if c.isalpha() else c for c in extension)


def attributes(spec: dict) -> bytes:
    patterns = [case_insensitive(item) for item in spec.get("lfs_extensions", [])]
    patterns += spec.get("lfs_paths", [])
    lines = ["* -text", *(f"{item} filter=lfs diff=lfs merge=lfs -text" for item in patterns)]
    return ("\n".join(lines) + "\n").encode()


def require_space(path: Path, needed: int) -> None:
    free = shutil.disk_usage(path).free
    if free < needed + SPACE_MARGIN:
        raise StudyError(f"insufficient disk: {free} bytes free, {needed + SPACE_MARGIN} needed")


class BlobStore:
    def __init__(self, root: Path) -> None:
        self.root = root
        root.mkdir(mode=0o700)

    def add(self, chunks, mode: str) -> dict:
        checksum, size = hashlib.sha256(), 0
        fd, name = tempfile.mkstemp(dir=self.root, prefix=".partial-")
        with os.fdopen(fd, "wb") as stream:
            for chunk in chunks:
                checksum.update(chunk)
                size += len(chunk)
                stream.write(chunk)
        entry = {"bytes": size, "sha256": checksum.hexdigest(), "mode": mode}
        os.chmod(name, 0o555 if mode == EXECUTABLE else 0o444)
        os.replace(name, self.root / blob_name(entry))
        return entry

    def add_bytes(self, data: bytes, mode: str = REGULAR) -> dict:
        return self.add([data], mode)

    def add_file(self, source: Path, mode: str = REGULAR) -> dict:
        fd = os.open(source, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        with os.fdopen(fd, "rb") as stream:
            if not stat.S_ISREG(os.fstat(fd).st_mode):
                raise StudyError(f"{source.name} is not a regular file")
            return self.add(iter(lambda: stream.read(BLOCK), b""), mode)


def corpus_member(corpus: Path, relative: str) -> Path:
    path = plain_path(corpus / check_path(relative))
    if (path / ".git").is_symlink():
        raise StudyError(f"{relative} has a linked .git directory")
    return path


def source_state(spec: dict, corpus: Path) -> dict[str, tuple]:
    pinned = [pin["path"] for rev in spec["revisions"] for pin in rev.get("files", {}).values()]
    found = {}
    for root in {corpus_member(corpus, item) for item in pinned or [spec["source"]]}:
        members = [root]
        for parent, dirs, names in os.walk(root):
            members += [Path(parent) / name for name in (*dirs, *names)]
        for path in members:
            info = path.lstat()
            state = (info.st_ino, info.st_mode, info.st_size, info.st_mtime_ns, info.st_ctime_ns)
            found[str(path)] = state
    return found


def _refuse_volatile(name: str, inputs: Path) -> None:
    from .runner import VOLATILE, filesystem

    if name in json.loads(PINS.read_text())["datasets"]:
        kind = filesystem(inputs)["type"]
        if kind in VOLATILE:
            raise StudyError(f"the input root is on {kind}; a corpus needs a real disk")


def _git(repo: Path, *args: str) -> list[str]:
    return ["git", "-c", "core.hooksPath=/dev/null", "-C", str(repo), *args]


def _git_env() -> dict[str, str]:
    return {
        "PATH": os.environ["PATH"],
        "HOME": "/nonexistent",
        "LANG": "C.UTF-8",
        "GIT_CONFIG_GLOBAL": "/dev/null",
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_OPTIONAL_LOCKS": "0",
        "GIT_NO_LAZY_FETCH": "1",
    }


def git_entries(repo: Path, commit: str, drop: set[str]) -> tuple[dict, list[str]]:
    command = _git(repo, "ls-tree", "-r", "-z", "-l", "--full-tree", commit)
    raw = subprocess.run(command, env=_git_env(), capture_output=True, check=False)
    if raw.returncode:
        detail = raw.stderr.decode(errors="replace").strip()[-300:]
        raise StudyError(f"cannot read pinned commit {commit}: {detail}")
    entries, dropped = {}, []
    for record in filter(None, raw.stdout.split(b"\0")):
        meta, path = record.split(b"\t", 1)
        mode, kind, oid, size = meta.decode().split()
        name = check_path(path.decode(errors="surrogateescape"))
        if Path(name).name in drop:
            dropped.append(name)
            continue
        if kind != "blob" or mode not in {REGULAR, EXECUTABLE}:
            raise StudyError(f"unsupported entry {mode} {kind} {name} in {commit}")
        entries[name] = (oid, mode, int(size))
    return entries, sorted(dropped)


def _extract(repo: Path, wanted: set[tuple[str, str]], store: BlobStore) -> dict:
    found = {}
    command = _git(repo, "cat-file", "--batch")
    with subprocess.Popen(
        command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=_git_env()
    ) as process:
        for oid, mode in sorted(wanted):
            process.stdin.write(f"{oid}\n".encode())
            process.stdin.flush()
            header = process.stdout.readline().split()
            if len(header) != 3 or header[1] != b"blob":
                raise StudyError(f"blob {oid} is unavailable in the source history")
            found[oid, mode] = store.add(_exactly(process.stdout, int(header[2])), mode)
            if process.stdout.read(1) != b"\n":
                raise StudyError(f"blob {oid} has an unexpected length")
        process.stdin.close()
    if process.returncode:
        raise StudyError("git cat-file failed while reading the pinned history")
    return found


def _exactly(stream, remaining: int):
    while remaining:
        block = stream.read(min(remaining, BLOCK))
        if not block:
            raise StudyError("the source history ended inside a blob")
        remaining -= len(block)
        yield block


def _history(spec: dict, corpus: Path, store: BlobStore) -> tuple[list[dict], list[str]]:
    repo = corpus_member(corpus, spec["source"])
    drop = set(spec.get("drop", []))
    listed = [(rev, *git_entries(repo, rev["commit"], drop)) for rev in spec["revisions"]]
    sizes = {(oid, mode): size for _, tree, _ in listed for oid, mode, size in tree.values()}
    require_space(store.root, sum(sizes.values()))
    blobs = _extract(repo, set(sizes), store)
    attrs = store.add_bytes(attributes(spec))
    revisions, dropped = [], set()
    for rev, tree, removed in listed:
        files = {name: blobs[oid, mode] for name, (oid, mode, _) in tree.items()}
        revisions.append({"label": rev["commit"][:7], "files": {**files, ATTRIBUTES: attrs}})
        dropped.update(removed)
    return revisions, sorted(dropped)


def _series(spec: dict, corpus: Path, store: BlobStore) -> list[dict]:
    pins = {
        pin["sha256"]: pin["bytes"] for rev in spec["revisions"] for pin in rev["files"].values()
    }
    require_space(store.root, sum(pins.values()))
    attrs = store.add_bytes(attributes(spec))
    revisions = []
    for rev in spec["revisions"]:
        files = {}
        for name, pin in rev["files"].items():
            entry = store.add_file(corpus_member(corpus, pin["path"]))
            if (entry["bytes"], entry["sha256"]) != (pin["bytes"], pin["sha256"]):
                raise StudyError(f"{pin['path']} does not match its pinned identity")
            files[name] = entry
        revisions.append({"label": rev["label"], "files": {**files, ATTRIBUTES: attrs}})
    return revisions


def ignored_paths(files: dict[str, dict], blobs: Path) -> list[str]:
    rules = [path for path in files if Path(path).name == ".gitignore"]
    if not rules:
        return []
    with tempfile.TemporaryDirectory(dir=blobs.parent, prefix=".ignore-") as scratch:
        root = Path(scratch)
        subprocess.run(["git", "init", "-q", root], env=_git_env(), check=True)
        for path in rules:
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(blobs / blob_name(files[path]), root / path)
        result = subprocess.run(
            _git(
                root, "-c", "core.ignoreCase=false", "check-ignore", "--no-index", "-z", "--stdin"
            ),
            input="\0".join(sorted(files)).encode() + b"\0",
            env=_git_env(),
            capture_output=True,
            check=False,
        )
    if result.returncode not in {0, 1}:
        raise StudyError("git check-ignore could not evaluate the recorded ignore rules")
    return sorted(item.decode() for item in result.stdout.split(b"\0") if item)


def newly_ignored(prepared: dict, blobs: Path) -> list[str]:
    trees = [{}, *(rev["files"] for rev in prepared["revisions"])]
    branches = (prepared["topology"] or {}).values()
    steps = [*pairwise(trees), *((trees[item["base"]], item["files"]) for item in branches)]
    hidden = (set(ignored_paths(after, blobs)) - before.keys() for before, after in steps)
    return sorted(set().union(*hidden))


def all_trees(prepared: dict) -> list[dict]:
    topology = prepared.get("topology") or {}
    return [rev["files"] for rev in prepared["revisions"]] + [
        branch["files"] for branch in topology.values()
    ]


def needed_blobs(prepared: dict) -> dict[str, dict]:
    return {blob_name(e): e for tree in all_trees(prepared) for e in tree.values()}


def metadata(name: str, label: str, spec: dict) -> dict:
    return {
        "schema": SCHEMA,
        "name": name,
        "label": label,
        **{key: spec.get(key) for key in CARRIED},
        "talos_config": spec.get("talos_config", {}),
        "memory_floor_bytes": spec.get("memory_floor_bytes", 512 << 20),
    }


def tree_facts(files: dict[str, dict]) -> dict:
    return {
        "manifest_sha256": content_digest(files),
        "tree_sha256": digest(files),
        "bytes": sum(entry["bytes"] for entry in files.values()),
    }


def finish(name: str, label: str, spec: dict, revisions: list, staging: Path, **extra) -> dict:
    for revision in revisions:
        files = dict(sorted(revision["files"].items()))
        revision.update(files=files, **tree_facts(files))
    prepared = {
        **metadata(name, label, spec),
        "revisions": revisions,
        "topology": extra.get("topology"),
    }
    prepared["exclusions"] = exclusions(all_trees(prepared), extra.get("dropped", []))
    validate(prepared, spec, label)
    if ignored := newly_ignored(prepared, staging / "blobs"):
        raise StudyError(f"ignore rules hide newly tracked paths: {ignored[:5]}")
    return {**prepared, "inputs_digest": digest(prepared)}


def validate(prepared: dict, spec: dict, label: str) -> None:
    name, revisions = prepared["name"], prepared["revisions"]
    expected = metadata(name, label, spec)
    if prepared.keys() != {*expected, "revisions", "topology", "exclusions"}:
        raise StudyError("the prepared manifest has missing or unknown fields")
    if changed := sorted(key for key in expected if prepared[key] != expected[key]):
        raise StudyError(f"prepared {', '.join(changed)} differs from the {name} definition")
    if not revisions or (label == "corpus" and prepared["topology"] is not None):
        raise StudyError("the prepared history does not match its definition")
    check_topology(prepared["topology"], len(revisions))
    pins = spec["revisions"] if label == "corpus" else [{}] * len(revisions)
    if len(pins) != len(revisions):
        raise StudyError(f"{name} has {len(revisions)} revisions; {len(pins)} are pinned")
    for pin, revision in zip(pins, revisions, strict=True):
        files = revision["files"]
        check_tree(files)
        facts = tree_facts(files)
        title = pin.get("label") or pin.get("commit", "")[:7] or revision["label"]
        if revision["label"] != title or not title.isprintable():
            raise StudyError("a prepared revision has an unsafe or unexpected label")
        if spec["kind"] == "files" and any(e["mode"] != REGULAR for e in files.values()):
            raise StudyError(f"{name} {title}: a pinned file has the wrong mode")
        if pin.get("manifest_sha256") not in {None, facts["manifest_sha256"]}:
            found = facts["manifest_sha256"]
            raise StudyError(f"{name} {revision['label']}: manifest {found} differs from its pin")
        if any(revision[key] != value for key, value in facts.items()):
            raise StudyError(f"{name} {revision['label']}: the recorded totals are wrong")
        if not set(revision.get("lazy", [])) <= files.keys():
            raise StudyError(f"{name} {revision['label']}: a lazy path is not in the tree")
    trees, data = all_trees(prepared), attributes(spec)
    rules = {"bytes": len(data), "sha256": hashlib.sha256(data).hexdigest(), "mode": REGULAR}
    if any(files.get(ATTRIBUTES) != rules for files in trees):
        raise StudyError(f"{name} does not use the defined LFS attributes")
    dropped = [check_path(path) for path in prepared["exclusions"]["dropped"]]
    if any(Path(path).name not in spec.get("drop", []) for path in dropped):
        raise StudyError(f"{name} drops a path outside its definition")
    if prepared["exclusions"] != exclusions(trees, dropped):
        raise StudyError(f"{name} has inaccurate exclusion records")
    blobs = needed_blobs(prepared)
    if any(blobs[blob_name(entry)] != entry for files in trees for entry in files.values()):
        raise StudyError(f"{name} gives one blob two lengths")


def prepare(inputs: Path, name: str, corpus: Path | None = None) -> Path:
    from .fixtures import FIXTURES, build_fixture

    inputs = plain_path(inputs)
    _refuse_volatile(name, inputs)
    inputs.mkdir(mode=0o700, parents=True, exist_ok=True)
    staging = Path(tempfile.mkdtemp(dir=inputs, prefix=f".{name}-"))
    try:
        store = BlobStore(staging / "blobs")
        if name in FIXTURES:
            prepared = build_fixture(name, store, staging)
        elif (spec := load_pins().get(name)) is None:
            raise StudyError(f"unknown dataset {name!r}")
        elif corpus is None or not corpus.is_dir():
            raise StudyError(f"{name} needs an existing --corpus directory")
        else:
            before, dropped = source_state(spec, corpus), []
            if spec["kind"] == "git-history":
                revisions, dropped = _history(spec, corpus, store)
            else:
                revisions = _series(spec, corpus, store)
            if source_state(spec, corpus) != before:
                raise StudyError(f"the {name} source changed while it was copied")
            prepared = finish(name, "corpus", spec, revisions, staging, dropped=dropped)
        write_json_once(staging / MANIFEST, prepared)
        final = inputs / f"{name}-{prepared['inputs_digest'][:12]}"
        if final.exists():
            raise StudyError(f"{final.name} is already prepared")
        staging.rename(final)
        return final
    finally:
        if staging.exists():
            shutil.rmtree(staging)


def load_prepared(path: Path) -> dict:
    from .fixtures import FIXTURES, fixture_spec

    path = plain_path(path)
    manifest, blobs = plain_path(path / MANIFEST), plain_path(path / "blobs")
    if {item.name for item in path.iterdir()} != {MANIFEST, "blobs"} or not manifest.is_file():
        raise StudyError("a prepared directory holds only its manifest and blobs")
    try:
        prepared = json.loads(manifest.read_text())
        if prepared.get("schema") != SCHEMA:
            raise StudyError("unknown prepared input schema")
        recorded, name = prepared.pop("inputs_digest"), prepared["name"]
        if digest(prepared) != recorded:
            raise StudyError("the prepared manifest no longer matches its digest")
        fixture = name in FIXTURES
        spec = fixture_spec(name) if fixture else load_pins().get(name)
        if spec is None:
            raise StudyError(f"unknown dataset {name!r}")
        validate(prepared, spec, "fixture" if fixture else "corpus")
    except MALFORMED as exc:
        raise StudyError(f"the prepared manifest is malformed: {exc!r}") from exc
    _check_blobs(blobs, needed_blobs(prepared))
    return {**prepared, "inputs_digest": recorded}


def _check_blobs(blobs: Path, expected: dict[str, dict]) -> None:
    present = {item.name for item in blobs.iterdir()}
    if present != expected.keys():
        raise StudyError(f"prepared blobs differ: {sorted(present ^ expected.keys())[:3]}")
    for name, entry in expected.items():
        info = (blobs / name).lstat()
        mode = stat.S_IFREG | (0o555 if entry["mode"] == EXECUTABLE else 0o444)
        if (info.st_mode, info.st_size) != (mode, entry["bytes"]):
            raise StudyError(f"prepared blob {name} changed its type, mode or length")


def guard(path: Path, prepared: dict) -> dict:
    if load_prepared(path) != prepared:
        raise StudyError("the prepared manifest changed after it was loaded")
    expected = needed_blobs(prepared)
    for name, entry in expected.items():
        if identity(path / "blobs" / name) != entry:
            raise StudyError(f"prepared blob {name} changed")
    return {"files_checked": len(expected), "inputs_digest": prepared["inputs_digest"]}
