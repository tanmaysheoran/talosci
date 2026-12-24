from __future__ import annotations

import fcntl
import hashlib
import json
import os
import re
import secrets
import shutil
import stat
from contextlib import contextmanager
from pathlib import Path

JOURNAL = "raw.jsonl"
MANIFEST = "manifest.json"
SEAL = "seal.json"
OWNER = ".transfer-study-owner"
RUN_ID = re.compile(r"[0-9]{8}T[0-9]{6}-[0-9a-f]{12}-[0-9a-f]{6}")
GENESIS = "0" * 64
PACKAGE = Path(__file__).resolve().parent
SOURCE_TREE = PACKAGE.parents[2]


class StudyError(RuntimeError):
    pass


def canonical(value) -> bytes:
    return json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()


def digest(value) -> str:
    return hashlib.sha256(canonical(value)).hexdigest()


def file_sha256(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def open_regular(path: Path):
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except (FileNotFoundError, PermissionError):
        raise
    except OSError as exc:
        raise StudyError(f"{path.name} is not a regular file") from exc
    if not stat.S_ISREG(os.fstat(fd).st_mode):
        os.close(fd)
        raise StudyError(f"{path.name} is not a regular file")
    return os.fdopen(fd, "rb")


def read_regular(path: Path) -> bytes:
    with open_regular(path) as stream:
        return stream.read()


def regular_sha256(path: Path) -> str:
    with open_regular(path) as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def _create(path: Path, data: bytes, mode: int) -> None:
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW
    with os.fdopen(os.open(path, flags, 0o600), "wb") as stream:
        stream.write(data)
        stream.flush()
        os.fchmod(stream.fileno(), mode)
        os.fsync(stream.fileno())


def write_once(path: Path, data: bytes, mode: int = 0o444) -> None:
    staged = path.with_name(f".partial-{secrets.token_hex(8)}")
    try:
        _create(staged, data, mode)
        os.link(staged, path, follow_symlinks=False)
    except FileExistsError as exc:
        raise StudyError(f"{path.name} already exists; recorded files are immutable") from exc
    finally:
        staged.unlink(missing_ok=True)


def write_json_once(path: Path, value) -> None:
    text = json.dumps(value, indent=1, sort_keys=True, allow_nan=False)
    write_once(path, text.encode() + b"\n")


def plain_path(path: Path) -> Path:
    absolute = Path(os.path.abspath(path))
    for part in (absolute, *absolute.parents):
        if part.is_symlink():
            raise StudyError(f"{part} is a symbolic link; use a real directory")
    return absolute


def plain_name(name: str) -> str:
    if name in {"", ".", ".."} or "/" in name or "\0" in name:
        raise StudyError(f"{name!r} is not a plain name")
    return name


def check_run_id(run_id: str) -> str:
    if not RUN_ID.fullmatch(run_id):
        raise StudyError("--resume takes the ID of a recorded run, not a path")
    return run_id


@contextmanager
def single_writer(directory: Path):
    fd = os.open(directory, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as exc:
            raise StudyError(f"another process is writing run {directory.name}") from exc
        except OSError as exc:
            raise StudyError(f"the results filesystem cannot lock a run: {exc}") from exc
        yield
    finally:
        os.close(fd)


def inside(child: Path, parent: Path) -> bool:
    return child == parent or parent in child.parents


def _aliases(path: Path, guard: Path) -> bool:
    return guard.exists() and any(
        part.exists() and os.path.samefile(part, guard) for part in (path, *path.parents)
    )


def separate_roots(roots: dict[str, Path], protected: dict[str, Path]) -> dict[str, Path]:
    checked = {name: plain_path(path) for name, path in roots.items()}
    names = sorted(checked)
    for index, first in enumerate(names):
        for second in names[index + 1 :]:
            a, b = checked[first], checked[second]
            if inside(a, b) or inside(b, a) or _aliases(a, b) or _aliases(b, a):
                raise StudyError(f"the {first} and {second} roots overlap")
    for name, path in checked.items():
        if inside(Path.home(), path):
            raise StudyError(f"the {name} root would cover the home directory")
        for label, guard in protected.items():
            guard = guard.resolve()
            if inside(path, guard) or inside(guard, path) or _aliases(path, guard):
                raise StudyError(f"the {name} root overlaps the protected {label}")
    return checked


class Workspace:
    def __init__(self, root: Path, run_id: str) -> None:
        self.run_id = plain_name(run_id)
        self.parent = root
        self.root = root / run_id

    def create(self) -> None:
        plain_path(self.root)
        self.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.root.mkdir(mode=0o700)
        self._mark(self.root)

    def adopt(self, recognized: set[str]) -> None:
        plain_path(self.root)
        if not self.root.exists():
            self.create()
            return
        self._require_owned(self.root)
        for item in sorted(self.root.iterdir()):
            if item.name == OWNER:
                continue
            if item.name not in recognized:
                raise StudyError(f"refusing to touch {item}: it is not a planned unit")
            self._require_owned(item)

    def unit(self, name: str) -> Path:
        path = plain_path(self.root / plain_name(name))
        path.mkdir(mode=0o700)
        self._mark(path)
        return path

    def reclaim(self, name: str) -> None:
        path = self.root / plain_name(name)
        if os.path.lexists(path):
            self.remove(path)

    def remove(self, path: Path) -> None:
        self._require_owned(path)
        for item in path.iterdir():
            if item.name == OWNER:
                continue
            if item.is_dir() and not item.is_symlink():
                shutil.rmtree(item)
            else:
                item.unlink()
        (path / OWNER).unlink()
        path.rmdir()

    def close(self) -> None:
        if any(item.name != OWNER for item in self.root.iterdir()):
            raise StudyError("the run workspace still holds a unit directory")
        self.remove(self.root)

    def _mark(self, path: Path) -> None:
        _create(path / OWNER, self.run_id.encode(), 0o444)

    def _require_owned(self, path: Path) -> None:
        direct = plain_path(path) == self.root or path.parent == self.root
        if not direct or not os.path.lexists(path / OWNER):
            raise StudyError(f"refusing to touch {path}: it was not created by this run")
        if read_regular(path / OWNER) != self.run_id.encode():
            raise StudyError(f"refusing to touch {path}: its owner marker does not name this run")


class Journal:
    def __init__(self, path: Path, run_id: str) -> None:
        self.path = path
        self.run_id = run_id
        self.records = read_journal(path) if os.path.lexists(path) else []
        self.head = _line_digest(self.records[-1]) if self.records else GENESIS
        if any(record["run_id"] != run_id for record in self.records):
            raise StudyError("the journal belongs to another run")

    def append(self, record: dict) -> dict:
        body = {**record, "run_id": self.run_id, "seq": len(self.records), "prev": self.head}
        line = canonical(body)
        flags = os.O_WRONLY | os.O_CREAT | os.O_APPEND | os.O_NOFOLLOW
        fd = os.open(self.path, flags, 0o600)
        with os.fdopen(fd, "ab") as stream:
            stream.write(line + b"\n")
            stream.flush()
            os.fsync(stream.fileno())
        self.head = hashlib.sha256(line).hexdigest()
        self.records.append(json.loads(line))
        return self.records[-1]


def _line_digest(record: dict) -> str:
    return hashlib.sha256(canonical(record)).hexdigest()


def read_journal(path: Path) -> list[dict]:
    raw = read_regular(path)
    if raw and not raw.endswith(b"\n"):
        raise StudyError("the journal ends in a partial record")
    records, head = [], GENESIS
    for seq, line in enumerate(raw.splitlines()):
        try:
            record = json.loads(line)
        except ValueError as exc:
            raise StudyError(f"journal record {seq} is not JSON") from exc
        if record.get("seq") != seq or record.get("prev") != head or canonical(record) != line:
            raise StudyError(f"journal record {seq} breaks the recorded chain")
        head = hashlib.sha256(line).hexdigest()
        records.append(record)
    return records


def seal_run(directory: Path, journal: Journal, attachments: dict[str, str]) -> dict:
    seal = {
        "schema": "talos-transfer-seal/1",
        "run_id": journal.run_id,
        "records": len(journal.records),
        "head": journal.head,
        "manifest_sha256": regular_sha256(directory / MANIFEST),
        "attachments": attachments,
    }
    write_json_once(directory / SEAL, seal)
    with open_regular(directory / JOURNAL) as stream:
        os.fchmod(stream.fileno(), 0o444)
    return seal


def load_run(directory: Path, *, sealed: bool = True) -> tuple[dict, list[dict]]:
    directory = plain_path(directory)
    manifest = json.loads(read_regular(directory / MANIFEST))
    if manifest.get("schema") != "talos-transfer-run/1":
        raise StudyError("unknown run manifest schema")
    if manifest["plan_digest"] != digest(manifest["plan"]):
        raise StudyError("the run manifest no longer matches its plan digest")
    if directory.name != manifest["run_id"]:
        raise StudyError("the run directory name differs from its run ID")
    journal = directory / JOURNAL
    records = read_journal(journal) if os.path.lexists(journal) else []
    if any(record["run_id"] != manifest["run_id"] for record in records):
        raise StudyError("the journal belongs to another run")
    if not sealed:
        return manifest, records
    if not os.path.lexists(directory / SEAL):
        raise StudyError("the run is not sealed; resume it or inspect it with verify --unsealed")
    seal = json.loads(read_regular(directory / SEAL))
    head = _line_digest(records[-1]) if records else GENESIS
    if (seal["records"], seal["head"]) != (len(records), head):
        raise StudyError("the journal differs from its seal")
    if seal["manifest_sha256"] != regular_sha256(directory / MANIFEST):
        raise StudyError("the manifest differs from its seal")
    for name, expected in seal["attachments"].items():
        if regular_sha256(directory / plain_name(name)) != expected:
            raise StudyError(f"{name} differs from its seal")
    return manifest, records


class Redactor:
    def __init__(self) -> None:
        self.pairs: dict[str, str] = {}

    def add(self, value: str | Path, shown: str) -> None:
        if len(str(value)) > 1:
            self.pairs[str(value)] = shown

    def text(self, value: str) -> str:
        for hidden in sorted(self.pairs, key=len, reverse=True):
            value = value.replace(hidden, self.pairs[hidden])
        return value

    def apply(self, value):
        if isinstance(value, str):
            return self.text(value)
        if isinstance(value, dict):
            return {self.text(key): self.apply(item) for key, item in value.items()}
        if isinstance(value, list | tuple):
            return [self.apply(item) for item in value]
        return value
