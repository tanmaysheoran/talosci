#!/usr/bin/env python3
from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys

DIRECTORIES = (
    ".cargo/",
    "crates/",
    "python/talos_ci/cli/",
    "python/talos_ci/mcp_server/",
    "python/talos_ci/remote/",
    "python/talos_ci/server/",
    "scripts/durability/",
    "tests/",
)
FILES = {
    ".github/workflows/cas-durability.yml",
    ".github/workflows/ci.yml",
    "Cargo.lock",
    "Cargo.toml",
    "enhancement plans/2.md",
    "pyproject.toml",
    "rust-toolchain",
    "rust-toolchain.toml",
    "uv.lock",
}
MODULE = re.compile(r"python/talos_ci/[^/]+\.pyi?")


def affects_storage(path: str) -> bool:
    return path in FILES or path.startswith(DIRECTORIES) or bool(MODULE.fullmatch(path))


def git(*arguments: str) -> str:
    return subprocess.run(["git", *arguments], check=True, capture_output=True, text=True).stdout


def changed_paths(base: str, head: str, *, direct: bool) -> list[str]:
    for revision in (base, head):
        git("cat-file", "-e", f"{revision}^{{commit}}")
    start = base if direct else git("merge-base", base, head).strip()
    listed = git("diff", "--name-only", "--no-renames", "-z", start, head)
    return [path for path in listed.split("\0") if path]


def classify(base: str, head: str, *, direct: bool = False) -> tuple[bool, str]:
    if not base or not head or set(base) == {"0"}:
        return True, "No comparison revision is available; the full matrix is required."
    try:
        paths = changed_paths(base, head, direct=direct)
    except (OSError, subprocess.CalledProcessError) as exc:
        return True, f"The comparison is incomplete ({exc}); the full matrix is required."
    if not paths:
        return True, "The comparison lists no files; the full matrix is required."
    affected = [path for path in paths if affects_storage(path)]
    if affected:
        return True, f"{len(affected)} storage or publication paths changed, including {affected[0]}."
    return False, "No storage or publication paths changed."


def main() -> int:
    parser = argparse.ArgumentParser(description="Decide whether crash qualification is required.")
    parser.add_argument("--base", default="", help="revision to compare against")
    parser.add_argument("--head", default="", help="revision under review")
    parser.add_argument("--direct", action="store_true",
                        help="compare the revisions directly instead of from their merge base")
    args = parser.parse_args()
    full, reason = classify(args.base, args.head, direct=args.direct)
    print(reason)
    for variable, text in (
        ("GITHUB_OUTPUT", f"full={str(full).lower()}\n"),
        ("GITHUB_STEP_SUMMARY", f"{reason}\n"),
    ):
        if os.environ.get(variable):
            with open(os.environ[variable], "a") as output:
                output.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
