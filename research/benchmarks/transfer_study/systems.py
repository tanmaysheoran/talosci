from __future__ import annotations

import os
import shutil
import subprocess
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import urlsplit

from .custody import StudyError, digest, file_sha256
from .measure import Command

AUTHOR_NAME = "Transfer study"
AUTHOR_EMAIL = "transfer-study@example.invalid"


@dataclass(frozen=True)
class Arm:
    name: str
    system: str
    executable: str


class System:
    name = ""
    meta = ""
    lfs = False

    def __init__(self, executable: str, home: Path, dataset: dict) -> None:
        self.executable = executable
        self.home = home
        self.dataset = dataset

    def env(self, home: Path | None = None) -> dict[str, str]:
        home = home or self.home
        return {
            "PATH": os.environ["PATH"],
            "HOME": str(home),
            "TMPDIR": str(home),
            "LANG": "C.UTF-8",
            "TZ": "UTC",
            "NO_COLOR": "1",
            "GIT_CONFIG_GLOBAL": str(home / ".gitconfig"),
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_TERMINAL_PROMPT": "0",
            "TALOS_CONFIG_DIR": str(home / "talos"),
            "TALOS_NO_UPDATE_CHECK": "1",
        }

    def sh(self, *argv, cwd: Path, stdin: str | None = None) -> str:
        result = subprocess.run(
            [str(item) for item in argv],
            cwd=cwd,
            env=self.env(),
            input=stdin if stdin is not None else "",
            capture_output=True,
            text=True,
            check=False,
        )
        if result.returncode:
            detail = (result.stderr.strip() or result.stdout.strip())[-600:]
            raise StudyError(f"{' '.join(map(str, argv[:4]))} failed: {detail}")
        return result.stdout

    def cmd(self, *argv, cwd: Path, **env: str) -> Command:
        return Command([str(item) for item in argv], cwd, {**self.env(), **env}, env)


class GitSystem(System):
    name = "git"
    meta = ".git"

    @staticmethod
    def build(executable: str) -> dict:
        found = {"git": executable}
        if (lfs := shutil.which("git-lfs")) is not None:
            found["git-lfs"] = lfs
        result = {"system": "git", "tools": {}}
        for name, path in found.items():
            version = subprocess.run(
                [path, "--version"], capture_output=True, text=True, check=True
            )
            result["tools"][name] = {
                "version": version.stdout.strip(),
                "sha256": file_sha256(Path(path).resolve()),
            }
        return {**result, "digest": digest(result)}

    def setup(self, origin: str | None = None, credentials: tuple[str, str] | None = None) -> None:
        settings = {
            "user.name": AUTHOR_NAME,
            "user.email": AUTHOR_EMAIL,
            "init.defaultBranch": "main",
            "core.autocrlf": "false",
            "gc.autoDetach": "false",
            "maintenance.autoDetach": "false",
            "advice.detachedHead": "false",
            "credential.helper": "store",
        }
        if origin is None:
            for key, value in settings.items():
                self.sh(self.executable, "config", "--global", key, value, cwd=self.home)
            if self.lfs:
                self.sh(self.executable, "lfs", "install", "--skip-repo", cwd=self.home)
            return
        parts, path = urlsplit(origin), self.home / ".git-credentials"
        path.touch(mode=0o600)
        user, token = credentials
        path.write_text(f"{parts.scheme}://{user}:{token}@{parts.netloc}\n")

    def settings(self) -> list[str]:
        return self.sh(self.executable, "config", "--global", "--list", cwd=self.home).splitlines()

    def init(self, root: Path) -> None:
        self.sh(self.executable, "init", "-q", root, cwd=root.parent)
        if self.lfs:
            self.sh(self.executable, "lfs", "install", cwd=root)

    def configure_clone(self, root: Path) -> None:
        pass

    def upkeep(self) -> dict[str, dict]:
        checks = "every Git object" + (" and LFS objects at HEAD" if self.lfs else "")
        return {
            "gc": {"retention": "tool default"},
            "fsck": {"checks": checks},
            "fetch": {"checks": "remote references against local references"},
        }

    def head(self, root: Path) -> str:
        return self.sh(self.executable, "rev-parse", "HEAD", cwd=root).strip()

    def tracked(self, root: Path) -> set[str]:
        listing = self.sh(self.executable, "ls-files", "-z", cwd=root)
        return {item for item in listing.split("\0") if item}

    def check_pointers(self, root: Path, paths: list[str]) -> dict | None:
        if not self.lfs:
            return None
        listing = self.sh(self.executable, "lfs", "ls-files", "-n", cwd=root)
        stored = set(listing.splitlines())
        query = [self.executable, "check-attr", "-z", "--stdin", "filter"]
        fields = self.sh(*query, cwd=root, stdin="\0".join(paths) + "\0").split("\0")
        rows = range(0, len(fields) - 2, 3)
        expected = {fields[index] for index in rows if fields[index + 2] == "lfs"}
        if stored != expected:
            raise StudyError(f"LFS pointer set differs: {sorted(stored ^ expected)[:5]}")
        return {"lfs": len(stored), "git": len(paths) - len(stored)}

    def position(self, root: Path) -> dict:
        branch = self.sh(self.executable, "branch", "--show-current", cwd=root).strip()
        query = [self.executable, "for-each-ref", "--format=%(refname:lstrip=3) %(objectname)"]
        rows = self.sh(*query, "refs/remotes/origin", cwd=root).splitlines()
        refs = dict(row.split() for row in rows)
        refs.pop("HEAD", None)
        return {"head": self.head(root), "branch": branch or None, "refs": refs}

    def ancestry(self, root: Path, revision: str) -> dict[str, list[str]]:
        rows = self.sh(self.executable, "rev-list", "--parents", revision, cwd=root).splitlines()
        return {commit: parents for commit, *parents in map(str.split, rows)}

    def payloads(self, mode: str) -> str:
        if mode in {"none", "selected"} or (mode == "default" and not self.lfs):
            return {"default": "all_history"}.get(mode, mode)
        return {"default": "tip", "full": "all_history", "shallow": "tip"}[mode]

    def set_tip(self, root: Path, revision: str) -> None:
        self.sh(self.executable, "reset", "-q", "--soft", revision, cwd=root)

    def add_remote(self, root: Path, url: str) -> None:
        self.sh(self.executable, "remote", "add", "origin", url, cwd=root)

    def remove_remote(self, root: Path) -> None:
        if "origin" in self.sh(self.executable, "remote", cwd=root).split():
            self.sh(self.executable, "remote", "remove", "origin", cwd=root)

    def create_fs_remote(self, path: Path) -> str:
        self.sh(self.executable, "init", "-q", "--bare", "-b", "main", path, cwd=self.home)
        self.sh(self.executable, "config", "uploadpack.allowFilter", "true", cwd=path)
        return f"file://{path}"

    def start_branch(self, root: Path, name: str, revision: str) -> None:
        self.sh(self.executable, "switch", "-q", "-c", name, revision, cwd=root)

    def switch(self, root: Path, name: str) -> None:
        self.sh(self.executable, "switch", "-q", name, cwd=root)

    def branch_tip(self, root: Path, name: str) -> str:
        reference = f"refs/heads/{name}"
        return self.sh(self.executable, "rev-parse", reference, cwd=root).strip()

    def reports_clean(self, output: str) -> bool:
        return not output.strip()

    def reports_change(self, output: str, path: str) -> bool:
        return path in output or bool(output.strip() and not path.isascii())

    def delete_fs_branch(self, root: Path, _remote: Path, name: str) -> None:
        self.sh(self.executable, "push", "-q", "origin", "--delete", name, cwd=root)

    def add(self, root: Path, lazy=()) -> list[Command]:
        return [self.cmd(self.executable, "add", "-A", cwd=root)]

    def commit(self, root: Path, message: str) -> list[Command]:
        return [self.cmd(self.executable, "commit", "-q", "-m", message, cwd=root)]

    def merge(self, root: Path, branch: str) -> list[Command]:
        argv = ["merge", "-q", "--no-ff", "-m", f"Merge {branch}", branch]
        return [self.cmd(self.executable, *argv, cwd=root)]

    def status(self, root: Path) -> list[Command]:
        return [self.cmd(self.executable, "status", "--porcelain", cwd=root)]

    def log(self, root: Path) -> list[Command]:
        return [self.cmd(self.executable, "log", "--oneline", cwd=root)]

    def diff(self, root: Path, base: str, head: str) -> list[Command]:
        return [self.cmd(self.executable, "diff", "--stat", base, head, cwd=root)]

    def gc(self, root: Path) -> list[Command]:
        commands = [self.cmd(self.executable, "gc", "--quiet", cwd=root)]
        return commands + [self.cmd(self.executable, "lfs", "prune", cwd=root)] * self.lfs

    def fsck(self, root: Path) -> list[Command]:
        commands = [self.cmd(self.executable, "fsck", "--full", "--no-progress", cwd=root)]
        return commands + [self.cmd(self.executable, "lfs", "fsck", cwd=root)] * self.lfs

    def version(self, root: Path) -> list[Command]:
        argv = ["lfs", "version"] if self.lfs else ["--version"]
        return [self.cmd(self.executable, *argv, cwd=root)]

    def push(self, root: Path, branch: str) -> list[Command]:
        return [self.cmd(self.executable, "push", "-q", "origin", branch, cwd=root)]

    def clone(self, url: str, dest: Path, mode: str) -> list[Command]:
        clone = [self.executable, "clone", "-q"]
        if mode == "shallow":
            return [self.cmd(*clone, "--depth", "1", url, dest, cwd=dest.parent)]
        if mode == "partial" and self.lfs:
            return [self.cmd(*clone, url, dest, cwd=dest.parent, GIT_LFS_SKIP_SMUDGE="1")]
        if mode == "partial":
            flags = ["--filter=blob:none", "--no-checkout"]
            return [self.cmd(*clone, *flags, url, dest, cwd=dest.parent)]
        commands = [self.cmd(*clone, url, dest, cwd=dest.parent)]
        if mode == "full_history" and self.lfs:
            fetch = [self.executable, "lfs", "fetch", "--all", "origin"]
            commands.append(self.cmd(*fetch, cwd=dest))
        return commands

    def unsupported(self, _mode: str, _transport: str, _capabilities: list[str]) -> dict | None:
        return None

    def materialize(self, root: Path, paths: list[str], subset: list[str]) -> list[Command]:
        if self.lfs:
            include = f"--include={','.join(paths)}"
            return [self.cmd(self.executable, "lfs", "pull", include, cwd=root)]
        patterns = [f"/{item}" for item in subset]
        sparse = [self.executable, "sparse-checkout", "set", "--no-cone", *patterns]
        return [
            self.cmd(*sparse, cwd=root),
            self.cmd(self.executable, "checkout", "-q", "main", cwd=root),
        ]

    def pull(self, root: Path, branch: str) -> list[Command]:
        return [self.cmd(self.executable, "pull", "-q", "--ff-only", "origin", branch, cwd=root)]

    def fetch(self, root: Path) -> list[Command]:
        return [self.cmd(self.executable, "fetch", "-q", "origin", cwd=root)]

    def checkout(self, root: Path, revision: str) -> list[Command]:
        return [self.cmd(self.executable, "checkout", "-q", revision, cwd=root)]


class GitLfsSystem(GitSystem):
    name = "git-lfs"
    lfs = True

    @staticmethod
    def build(executable: str) -> dict:
        if shutil.which("git-lfs") is None:
            raise StudyError("the git-lfs arm needs an installed git-lfs executable")
        return GitSystem.build(executable)


def adapters() -> dict[str, type[System]]:
    from .talos_system import TalosSystem

    return {cls.name: cls for cls in (TalosSystem, GitLfsSystem, GitSystem)}


def parse_arm(text: str) -> Arm:
    name, separator, target = text.partition("=")
    system, _, executable = target.partition(":")
    if not separator or system not in adapters() or not name.replace("-", "").isalnum():
        raise StudyError("write each arm as NAME=talos:/path/to/talos, NAME=git-lfs or NAME=git")
    found = shutil.which(executable or "git") if system != "talos" or executable else None
    if found is None:
        raise StudyError(f"arm {name} has no installed executable")
    return Arm(name, system, os.path.abspath(found))
