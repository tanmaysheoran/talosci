"""Configuration shared by the local workbench and the hosted server."""

import os
from dataclasses import dataclass, field
from pathlib import Path


def config_dir() -> Path:
    return Path.home() / ".config" / "talos"


@dataclass(frozen=True, slots=True)
class ServerSettings:
    initial_project: Path | str | None = None
    projects_file: Path = field(default_factory=lambda: config_dir() / "projects.json")
    data_dir: Path | None = None
    static_dir: Path | str | None = field(default_factory=lambda: os.environ.get("TALOS_WEB_DIST"))
    auth_provider: str = "password"
    accounts_enabled: bool = False
    local_hosts: tuple[str, ...] = ("localhost", "127.0.0.1", "::1", "testserver")

    @property
    def mode(self) -> str:
        if self.data_dir is None:
            return "local"
        return "server" if self.accounts_enabled else "standalone"
