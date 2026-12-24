from __future__ import annotations

import json
import os
import subprocess
from pathlib import Path

from .custody import StudyError, digest, file_sha256
from .measure import Command
from .systems import AUTHOR_EMAIL, AUTHOR_NAME, System

LOG_LIMIT = "1000000"
SUBSET = "subset-v1"
LOCATE = """
import json, pathlib, talos_ci
from talos_ci import _native
print(json.dumps([_native.__file__, str(pathlib.Path(talos_ci.__file__).parent)]))
"""
TRACKED = """
import json, sys
from talos_ci.vcs import TalosRepository
repo = TalosRepository.open(sys.argv[1])
print(json.dumps([entry["path"] for entry in repo.snapshot_tree(sys.argv[2])["entries"]]))
"""
POSITION = """
import json, sys
from talos_ci.vcs import TalosRepository
repo = TalosRepository.open(sys.argv[1])
refs = {row["name"]: row["target"] for row in repo.remote_branches()}
head = repo.log("HEAD", limit=1)[0]["id"]
print(json.dumps({"head": head, "branch": repo.current_branch(), "refs": refs}))
"""
ANCESTRY = """
import json, sys
from talos_ci.vcs import TalosRepository
repo = TalosRepository.open(sys.argv[1])
print(json.dumps({row["id"]: row["parents"] for row in repo.log(sys.argv[2], limit=0)}))
"""


def interpreter(executable: str) -> Path:
    path = Path(executable).parent / "python"
    if not path.exists():
        raise StudyError("the Talos executable must sit beside its environment's Python")
    return path


class TalosSystem(System):
    name = "talos"
    meta = ".talos"

    @staticmethod
    def build(executable: str) -> dict:
        python = interpreter(executable)
        env = {"PATH": os.environ["PATH"], "HOME": "/nonexistent", "TALOS_NO_UPDATE_CHECK": "1"}

        def out(*argv) -> str:
            result = subprocess.run(argv, env=env, capture_output=True, text=True, check=False)
            if result.returncode:
                raise StudyError(f"cannot identify the Talos build: {result.stderr[-300:]}")
            return result.stdout

        native, package = map(Path, json.loads(out(python, "-I", "-c", LOCATE)))
        sources = {
            path.relative_to(package).as_posix(): file_sha256(path)
            for path in sorted(package.rglob("*.py"))
        }
        result = {
            "system": "talos",
            "version": out(executable, "version").strip().splitlines()[0],
            "executable_sha256": file_sha256(Path(executable)),
            "native_sha256": file_sha256(native),
            "package_sha256": digest(sources),
            "python": out(python, "-I", "-c", "import sys; print(sys.version.split()[0])").strip(),
        }
        return {**result, "digest": digest(result)}

    def setup(self, origin: str | None = None, credentials: tuple[str, str] | None = None) -> None:
        if origin is None:
            for key, value in (("user.name", AUTHOR_NAME), ("user.email", AUTHOR_EMAIL)):
                self.sh(self.executable, "config", key, value, "--global", cwd=self.home)
            return
        path = self.home / "talos" / "credentials"
        path.parent.mkdir(exist_ok=True)
        path.touch(mode=0o600)
        path.write_text(json.dumps({origin: credentials[1]}))

    def settings(self) -> list[str]:
        listing = self.sh(self.executable, "config", "--list", "--global", cwd=self.home)
        return listing.splitlines()

    def init(self, root: Path) -> None:
        self.sh(self.executable, "init", root, cwd=root.parent)
        (root / ".talosignore").unlink(missing_ok=True)
        self.configure_clone(root)

    def configure_clone(self, root: Path) -> None:
        for key, value in self.dataset.get("talos_config", {}).items():
            self.sh(self.executable, "config", key, value, cwd=root)

    def upkeep(self) -> dict[str, dict]:
        checks = "every stored object, layout and chunk"
        fetched = "remote references, then every reachable stored object, layout and chunk"
        return {
            "gc": {"retention": "pruned immediately"},
            "fsck": {"checks": checks},
            "fetch": {"checks": fetched},
        }

    def head(self, root: Path) -> str:
        status = self.sh(self.executable, "status", "--json", cwd=root)
        return json.loads(status)["head_snapshot"]

    def _query(self, script: str, root: Path, *args: str):
        python = interpreter(self.executable)
        return json.loads(self.sh(python, "-I", "-c", script, root, *args, cwd=root))

    def tracked(self, root: Path) -> set[str]:
        return set(self._query(TRACKED, root, self.head(root)))

    def check_pointers(self, _root: Path, _paths: list[str]) -> None:
        return None

    def position(self, root: Path) -> dict:
        state = self._query(POSITION, root)
        prefix = "refs/remotes/"
        refs = {
            name.removeprefix(prefix).partition("/")[2]: target
            for name, target in state["refs"].items()
        }
        return {**state, "refs": refs}

    def ancestry(self, root: Path, revision: str) -> dict[str, list[str]]:
        return self._query(ANCESTRY, root, revision)

    def payloads(self, mode: str) -> str:
        return {"default": "all_history", "full": "all_history", "shallow": "tip"}.get(mode, mode)

    def set_tip(self, root: Path, revision: str) -> None:
        self.sh(self.executable, "reset", "--soft", revision, cwd=root)

    def add_remote(self, root: Path, url: str) -> None:
        self.sh(self.executable, "remote", "add", "origin", url, cwd=root)

    def remove_remote(self, root: Path) -> None:
        if "origin" in json.loads(self.sh(self.executable, "remote", "list", "--json", cwd=root)):
            self.sh(self.executable, "remote", "remove", "origin", cwd=root)

    def create_fs_remote(self, path: Path) -> str:
        path.mkdir()
        return f"file://{path}"

    def start_branch(self, root: Path, name: str, revision: str) -> None:
        self.sh(self.executable, "branch", name, revision, cwd=root)
        self.switch(root, name)

    def switch(self, root: Path, name: str) -> None:
        self.sh(self.executable, "switch", name, cwd=root)

    def branch_tip(self, root: Path, name: str) -> str:
        listing = json.loads(self.sh(self.executable, "branch", "--json", cwd=root))
        return next(item["target"] for item in listing if item["name"] == name)

    def reports_clean(self, output: str) -> bool:
        return not any(word in output for word in ("Staged", "Unstaged", "Untracked", "conflict"))

    def reports_change(self, output: str, path: str) -> bool:
        return "".join(path.split()) in "".join(output.split())

    def delete_fs_branch(self, _root: Path, remote: Path, name: str) -> None:
        (remote / "refs/heads" / name).unlink()

    def add(self, root: Path, lazy=()) -> list[Command]:
        commands = [self.cmd(self.executable, "add", "-A", cwd=root)]
        if lazy:
            commands.append(self.cmd(self.executable, "add", "--lazy", *lazy, cwd=root))
        return commands

    def commit(self, root: Path, message: str) -> list[Command]:
        return [self.cmd(self.executable, "commit", "-m", message, cwd=root)]

    def merge(self, root: Path, branch: str) -> list[Command]:
        return [self.cmd(self.executable, "merge", "--no-ff", branch, cwd=root)]

    def status(self, root: Path) -> list[Command]:
        return [self.cmd(self.executable, "status", cwd=root)]

    def log(self, root: Path) -> list[Command]:
        return [self.cmd(self.executable, "log", "-n", LOG_LIMIT, cwd=root)]

    def diff(self, root: Path, base: str, head: str) -> list[Command]:
        return [self.cmd(self.executable, "diff", "--stat", base, head, cwd=root)]

    def gc(self, root: Path) -> list[Command]:
        return [self.cmd(self.executable, "gc", "--prune", "now", "--yes", cwd=root)]

    def fsck(self, root: Path) -> list[Command]:
        return [self.cmd(self.executable, "fsck", cwd=root)]

    def version(self, root: Path) -> list[Command]:
        return [self.cmd(self.executable, "version", cwd=root)]

    def push(self, root: Path, branch: str) -> list[Command]:
        return [self.cmd(self.executable, "push", "origin", branch, cwd=root)]

    def clone(self, url: str, dest: Path, mode: str) -> list[Command]:
        flags = {"shallow": ["--depth", "1"], "partial": ["--filter", "blob:none"]}.get(mode, [])
        return [self.cmd(self.executable, "clone", *flags, url, dest, cwd=dest.parent)]

    def unsupported(self, mode: str, transport: str, capabilities: list[str]) -> dict | None:
        if transport == "fs" or mode not in {"shallow", "partial"} or SUBSET in capabilities:
            return None
        return {"requested": mode, "requires": SUBSET, "advertised": capabilities}

    def materialize(self, root: Path, paths: list[str], _subset: list[str]) -> list[Command]:
        return [self.cmd(self.executable, "hydrate", *paths, cwd=root)]

    def pull(self, root: Path, branch: str) -> list[Command]:
        return [self.cmd(self.executable, "pull", "origin", branch, cwd=root)]

    def fetch(self, root: Path) -> list[Command]:
        return [self.cmd(self.executable, "fetch", "origin", cwd=root)]

    def checkout(self, root: Path, revision: str) -> list[Command]:
        return [self.cmd(self.executable, "checkout", revision, cwd=root)]
