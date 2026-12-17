"""Find and install updates for a copy of TalosCI made by site/install.sh."""

from __future__ import annotations

import os
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass, replace
from pathlib import Path
from typing import NoReturn
from urllib.parse import quote

INSTALLER_URL = "https://talosci.com/install.sh"
COMMITS_URL = "https://api.github.com/repos/tanmaysheoran/talosci/commits/"
CHECK_INTERVAL = 24 * 60 * 60
_ROOT = Path(__file__).resolve().parents[2]


@dataclass(frozen=True)
class Installation:
    """What the installer recorded in .talos-install."""

    root: Path
    ref: str
    commit: str
    components: tuple[str, ...]
    bin_dir: str

    @property
    def latest_file(self) -> Path:
        """The newest commit seen. Its modification time is the last check."""
        return self.root / ".talos-latest"


def find_installation() -> Installation | None:
    """Return the installer's record, or None for a checkout, wheel or container."""
    try:
        lines = (_ROOT / ".talos-install").read_text(encoding="utf-8").splitlines()
        values = dict(line.split("=", 1) for line in lines)
        return Installation(
            root=_ROOT,
            ref=values["ref"],
            commit=values["commit"],
            components=tuple(values["components"].split()),
            bin_dir=values["bin_dir"],
        )
    except (OSError, KeyError, ValueError):
        return None


def with_components(install: Installation, new: list[str]) -> Installation:
    """Add components to the ones already chosen."""
    names = tuple(dict.fromkeys([*install.components, *new]))
    return replace(install, components=("all",) if "all" in names else names)


def latest_commit(ref: str) -> str:
    """Ask GitHub which commit a branch, tag or commit name points to."""
    import httpx

    response = httpx.get(
        COMMITS_URL + quote(ref),
        headers={"Accept": "application/vnd.github.sha"},
        timeout=10,
        follow_redirects=True,
    )
    response.raise_for_status()
    return response.text.strip()


def update_available() -> bool:
    """Report a known update, and look for a new one in the background once a day."""
    install = find_installation()
    if install is None or not install.commit:
        return False
    try:
        latest = install.latest_file.read_text(encoding="utf-8")
        checked = install.latest_file.stat().st_mtime
    except OSError:
        latest, checked = "", 0.0
    if time.time() - checked > CHECK_INTERVAL:
        try:
            # Count this as today's check even if it fails, so being offline stays quiet.
            install.latest_file.write_text(latest, encoding="utf-8")
            subprocess.Popen(
                [sys.executable, "-m", "talos_ci.updates"],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                start_new_session=True,
            )
        except OSError:
            return False
    return bool(latest) and latest != install.commit


def run_installer(install: Installation) -> NoReturn:
    """Replace this process with the current installer, keeping the same choices."""
    import httpx

    response = httpx.get(INSTALLER_URL, timeout=30, follow_redirects=True)
    response.raise_for_status()
    # The installer deletes the running copy, so hand over instead of waiting for it.
    with tempfile.TemporaryFile() as script:
        script.write(response.content)
        script.seek(0)
        os.dup2(script.fileno(), 0)
    env = {
        **os.environ,
        "TALOS_REF": install.ref,
        "TALOS_HOME": str(install.root.parent),
        "TALOS_BIN_DIR": install.bin_dir,
    }
    os.execvpe("sh", ["sh", "-s", "--", *install.components], env)


def _refresh() -> None:
    install = find_installation()
    if install is not None:
        install.latest_file.write_text(latest_commit(install.ref), encoding="utf-8")


if __name__ == "__main__":
    _refresh()
