"""Project discovery and repo-scoped dependencies."""

from __future__ import annotations

import json
from dataclasses import asdict, dataclass
from datetime import UTC, datetime
from hashlib import sha256
from pathlib import Path
from tempfile import NamedTemporaryFile, TemporaryDirectory
from threading import RLock
from time import perf_counter
from typing import Annotated

from fastapi import APIRouter, Depends, HTTPException, Query, Request
from pydantic import BaseModel, Field

from talos_ci._native import StorageDurabilityError
from talos_ci.pipeline.schema import load_pipeline_config
from talos_ci.server.accounts import NAME
from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.settings import ServerSettings
from talos_ci.templates import Template, copy_template, template_path
from talos_ci.vcs import TalosRepository

router = APIRouter(prefix="/api", tags=["projects"])
_registry_lock = RLock()

RESERVED_PROJECT_NAMES: frozenset[str] = frozenset({
    "api",
    "ws",
    "v1",
    "assets",
    "new",
    "settings",
    "login",
    "logout",
    "admin",
    "account",
    "health",
    "static",
    "favicon.svg",
    "demo-data.json",
    "index.html",
    "robots.txt",
    "projects",
    "repos",
    "session",
})


@dataclass(frozen=True, slots=True)
class Project:
    id: str
    name: str
    path: Path


class ProjectRegistry:
    def __init__(self, settings: ServerSettings) -> None:
        self.settings = settings
        self.default: str | None = None
        if settings.initial_project is not None and settings.mode == "local":
            self.default = self.register(settings.initial_project).id

    def list(self) -> list[Project]:
        if self.settings.data_dir is not None:
            root = self.settings.data_dir.resolve() / "repos"
            return [
                Project(path.name, path.name, path) for path in sorted(root.iterdir())
                if NAME.fullmatch(path.name) and not path.is_symlink() and (path / ".talos").is_dir()
            ] if root.is_dir() else []
        with _registry_lock:
            try:
                records = json.loads(self.settings.projects_file.read_text())
            except FileNotFoundError:
                return []
            return [Project(row["id"], row["name"], Path(row["path"])) for row in records]

    def register(self, path: str | Path) -> Project:
        if self.settings.mode != "local":
            raise HTTPException(403, "Opening projects by path is only available in local mode.")
        root = TalosRepository.open(Path(path).expanduser()).root.resolve()
        project = Project(sha256(str(root).encode()).hexdigest()[:24], root.name, root)
        with _registry_lock:
            records = [project, *(p for p in self.list() if p.id != project.id)]
            dest = self.settings.projects_file
            dest.parent.mkdir(parents=True, exist_ok=True)
            tmp = None
            try:
                with NamedTemporaryFile(mode="w", dir=dest.parent, delete=False) as handle:
                    tmp = Path(handle.name)
                    json.dump([asdict(p) for p in records], handle, default=str, indent=2)
                tmp.replace(dest)
            finally:
                if tmp is not None:
                    tmp.unlink(missing_ok=True)
        return project

    def create(
        self,
        name: str,
        template: Template | None = None,
        *,
        author: str,
        description: str | None = None,
        regulation_profile: str | None = None,
    ) -> Project:
        if self.settings.data_dir is None:
            raise HTTPException(400, "Local projects are opened by path.")
        if NAME.fullmatch(name) is None:
            raise HTTPException(400, "Use letters, digits, dots, underscores, or hyphens.")
        if name.lower() in RESERVED_PROJECT_NAMES:
            raise HTTPException(400, f"Project name {name!r} is reserved.")
        parent = self.settings.data_dir.resolve() / "repos"
        path = parent / name
        try:
            source = template_path(template) if template else None
        except ValueError as exc:
            raise HTTPException(422, str(exc)) from exc
        with _registry_lock:
            if path.exists() or path.is_symlink():
                raise HTTPException(409, "Project already exists.")
            parent.mkdir(parents=True, exist_ok=True)
            with TemporaryDirectory(dir=parent, prefix=".new-project-") as temporary:
                repo = TalosRepository.init(Path(temporary))
                if source is not None:
                    repo.set_author_offset(0)
                    repo.add(copy_template(source, repo.root))
                    repo.commit(f"Initialize {template} project", author=author)
                meta: dict = {}
                if description and description.strip():
                    meta["description"] = description.strip()
                if regulation_profile and regulation_profile.strip():
                    meta["regulation_profile"] = regulation_profile.strip()
                if meta:
                    write_project_meta(repo.root, meta)
                Path(temporary).rename(path)
        return Project(name, name, path)

    def open(self, project_id: str) -> TalosRepository:
        for project in self.list():
            if project.id == project_id:
                try:
                    repo = TalosRepository.open(project.path)
                except StorageDurabilityError:
                    raise
                except RuntimeError as exc:
                    raise HTTPException(404, "Project is no longer available.") from exc
                if repo.root.resolve() == project.path:
                    return repo
                break
        raise HTTPException(404, "Project not found.")


def registry(request: Request) -> ProjectRegistry:
    return request.app.state.projects


def open_repo(
    repo: str, request: Request, user: CurrentUser,
    projects: Annotated[ProjectRegistry, Depends(registry)],
) -> TalosRepository:
    require_repo_role(request, user, repo, "read")
    started = perf_counter()
    repository = projects.open(repo)
    if hasattr(request.state, "authentication_seconds"):
        request.state.repository_seconds = perf_counter() - started
    return repository


Repository = Annotated[TalosRepository, Depends(open_repo)]


class OpenProject(BaseModel):
    path: str | None = Field(default=None, min_length=1)
    name: str | None = Field(default=None, min_length=1)
    template: Template | None = Field(default=None, max_length=64)
    description: str | None = Field(default=None, max_length=280)
    regulation_profile: str | None = Field(default=None, max_length=64)


def read_project_meta(root: Path) -> dict:
    meta_path = root / ".talos" / "workbench" / "project.json"
    if not meta_path.is_file():
        return {}
    try:
        data = json.loads(meta_path.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else {}
    except (OSError, ValueError):
        return {}


def write_project_meta(root: Path, meta: dict) -> None:
    meta_path = root / ".talos" / "workbench" / "project.json"
    meta_path.parent.mkdir(parents=True, exist_ok=True)
    meta_path.write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")


def _summarize_project(item: Project, request: Request) -> dict:
    meta = read_project_meta(item.path)
    summary: dict = {
        "description": meta.get("description") or "",
        "regulation_profile": meta.get("regulation_profile"),
        "branch_count": 0,
        "latest_snapshot": None,
        "updated_at": None,
        "last_run": None,
    }
    try:
        repo = TalosRepository.open(item.path)
        branches = repo.branches()
        summary["branch_count"] = len(branches)
        entries = repo.log(limit=1)
        if entries:
            head = entries[0]
            summary["latest_snapshot"] = {
                "id": head.get("id"),
                "message": head.get("message"),
                "author": head.get("author"),
                "actor_type": head.get("actor_type"),
                "timestamp": head.get("timestamp"),
                "gate_summary": head.get("gate_summary"),
            }
            summary["updated_at"] = head.get("timestamp")
            if not summary["regulation_profile"]:
                from talos_ci.pipeline.schema import load_snapshot_pipeline_config

                cfg = load_snapshot_pipeline_config(repo, head["id"])
                if cfg is not None:
                    summary["regulation_profile"] = cfg.project.regulation_profile
        elif (item.path / "talos.yaml").is_file() and not summary["regulation_profile"]:
            try:
                cfg = load_pipeline_config(item.path / "talos.yaml")
                summary["regulation_profile"] = cfg.project.regulation_profile
            except (RuntimeError, ValueError, OSError):
                summary["regulation_profile"] = summary.get("regulation_profile")
        if summary["updated_at"] is None and item.path.exists():
            summary["updated_at"] = datetime.fromtimestamp(item.path.stat().st_mtime, UTC).isoformat()
    except (RuntimeError, ValueError, OSError) as exc:
        summary["error"] = str(exc)

    try:
        jobs = getattr(request.app.state, "jobs", None)
        if jobs is not None:
            if hasattr(jobs, "latest_for_repo"):
                summary["last_run"] = jobs.latest_for_repo(item.id, item.path)
            else:
                for job in reversed(list(jobs.jobs.values())):
                    if job.repo == item.id:
                        summary["last_run"] = job.payload()
                        break
    except (RuntimeError, ValueError, OSError):
        summary["last_run"] = None

    return summary


@router.get("/projects")
def list_projects(
    request: Request,
    user: CurrentUser,
    projects: Annotated[ProjectRegistry, Depends(registry)],
    summary: bool = Query(default=False),
) -> dict:
    accounts = request.app.state.accounts
    user_roles = None if (accounts is None or user.admin) else accounts.roles_for_user(user)
    records = []
    for item in projects.list():
        role = "admin" if user_roles is None else user_roles.get(item.id)
        if role:
            record: dict = {"id": item.id, "name": item.name, "role": role}
            if projects.settings.mode == "local":
                record["path"] = str(item.path)
            if summary:
                record.update(_summarize_project(item, request))
            records.append(record)
    return {
        "projects": records,
        "default": projects.default or (records[0]["id"] if records else None),
        "mode": projects.settings.mode,
    }


@router.post("/projects", status_code=201)
def register_project(
    body: OpenProject,
    request: Request,
    user: CurrentUser,
    projects: Annotated[ProjectRegistry, Depends(registry)],
) -> dict:
    if projects.settings.mode != "local":
        if body.path is not None:
            raise HTTPException(403, "Opening projects by path is only available in local mode.")
        if body.name is None:
            raise HTTPException(400, "A project name is required.")
        project = projects.create(
            body.name,
            body.template,
            author=user.username,
            description=body.description,
            regulation_profile=body.regulation_profile,
        )
        accounts = request.app.state.accounts
        if accounts is not None:
            with accounts.connect() as db:
                db.execute("DELETE FROM repo_members WHERE repo = ?", (project.id,))
                db.execute(
                    "INSERT INTO repo_members(repo, username, role) VALUES (?, ?, 'admin')",
                    (project.id, user.username),
                )
        return {"id": project.id, "name": project.name, "role": "admin"}
    if body.path is None:
        raise HTTPException(400, "A repository path is required.")
    try:
        return asdict(projects.register(body.path))
    except StorageDurabilityError:
        raise
    except (RuntimeError, OSError, ValueError) as exc:
        raise HTTPException(400, str(exc)) from exc
