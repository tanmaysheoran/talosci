"""Configuration shared by the local workbench and the hosted server."""

import os
from dataclasses import dataclass, field
from pathlib import Path


def _default_docker_images() -> tuple[str, ...]:
    from talos_ci.workers.docker_runner import DEFAULT_DOCKER_IMAGES

    return DEFAULT_DOCKER_IMAGES


def _env_csv(name: str) -> tuple[str, ...]:
    raw = os.environ.get(name, "").strip()
    if not raw:
        return ()
    return tuple(part.strip() for part in raw.split(",") if part.strip())


def _transfer_capabilities() -> tuple[str, ...]:
    if "TALOS_TRANSFER_CAPABILITIES" in os.environ:
        return _env_csv("TALOS_TRANSFER_CAPABILITIES")
    from talos_ci.remote.negotiation import PROBE, READ, WRITE

    return PROBE, READ, WRITE


def config_dir() -> Path:
    override = os.environ.get("TALOS_CONFIG_DIR", "").strip()
    if override:
        return Path(override)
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
    max_upload_bytes: int = 256 * 1024 * 1024
    max_upload_files: int = 2000
    max_expanded_bytes: int = 512 * 1024 * 1024
    work_dir: Path | None = None
    allow_docker_workers: bool = False
    docker_images: tuple[str, ...] = field(default_factory=_default_docker_images)
    docker_max_cpus: int = 4
    docker_max_memory_gb: int = 8
    docker_max_minutes: int = 60
    docker_concurrency: int = 1
    worker_execution_mode: str = "hybrid"
    worker_lease_ttl_s: int = 60
    worker_secret: str | None = None
    rate_limit_enabled: bool = True
    oidc_issuer: str | None = field(default_factory=lambda: os.environ.get("TALOS_OIDC_ISSUER"))
    oidc_client_id: str | None = field(default_factory=lambda: os.environ.get("TALOS_OIDC_CLIENT_ID"))
    oidc_client_secret: str | None = field(default_factory=lambda: os.environ.get("TALOS_OIDC_CLIENT_SECRET"))
    oidc_display_name: str = field(default_factory=lambda: os.environ.get("TALOS_OIDC_DISPLAY_NAME") or "SSO")
    oidc_allowed_domains: tuple[str, ...] = field(default_factory=lambda: _env_csv("TALOS_OIDC_ALLOWED_DOMAINS"))
    github_client_id: str | None = field(default_factory=lambda: os.environ.get("TALOS_GITHUB_CLIENT_ID"))
    github_client_secret: str | None = field(default_factory=lambda: os.environ.get("TALOS_GITHUB_CLIENT_SECRET"))
    github_allowed_orgs: tuple[str, ...] = field(default_factory=lambda: _env_csv("TALOS_GITHUB_ALLOWED_ORGS"))

    transfer_capabilities: tuple[str, ...] = field(default_factory=_transfer_capabilities)

    group_install: bool = field(default_factory=lambda: os.environ.get("TALOS_GROUP_INSTALL") == "1")

    publication_preflight: bool = field(
        default_factory=lambda: os.environ.get("TALOS_PUBLICATION_PREFLIGHT") != "0"
    )
    initial_project_explicit: bool = False

    @property
    def mode(self) -> str:
        if self.data_dir is None:
            return "local"
        return "server" if self.accounts_enabled else "standalone"

    @property
    def effective_work_dir(self) -> Path | None:
        if self.work_dir is not None:
            return Path(self.work_dir).resolve()
        if self.data_dir is not None:
            return Path(self.data_dir).resolve() / "work"
        return None
