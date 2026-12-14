"""Project discovery and repo-scoped dependencies."""

from __future__ import annotations

import json
from dataclasses import asdict, dataclass
from hashlib import sha256
from pathlib import Path
from tempfile import NamedTemporaryFile, TemporaryDirectory
from threading import RLock
from typing import Annotated

from fastapi import APIRouter, Depends, HTTPException, Request
from pydantic import BaseModel, Field

from talos_ci.server.accounts import NAME
from talos_ci.server.auth import CurrentUser, require_repo_role, role_for
from talos_ci.server.settings import ServerSettings
from talos_ci.templates import Template, copy_template, template_path
from talos_ci.vcs import TalosRepository

router = APIRouter(prefix="/api", tags=["projects"])
_registry_lock = RLock()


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

    def create(self, name: str, template: Template | None = None, *, author: str) -> Project:
        if self.settings.data_dir is None:
            raise HTTPException(400, "Local projects are opened by path.")
        if NAME.fullmatch(name) is None:
            raise HTTPException(400, "Use letters, digits, dots, underscores, or hyphens.")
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
                    repo.add(copy_template(source, repo.root))
                    repo.commit(f"Initialize {template} project", author=author)
                Path(temporary).rename(path)
        return Project(name, name, path)

    def open(self, project_id: str) -> TalosRepository:
        for project in self.list():
            if project.id == project_id:
                try:
                    repo = TalosRepository.open(project.path)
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
    return projects.open(repo)


Repository = Annotated[TalosRepository, Depends(open_repo)]


class OpenProject(BaseModel):
    path: str | None = Field(default=None, min_length=1)
    name: str | None = Field(default=None, min_length=1)
    template: Template | None = None


@router.get("/projects")
def list_projects(
    request: Request, user: CurrentUser, projects: Annotated[ProjectRegistry, Depends(registry)]
) -> dict:
    records = []
    for item in projects.list():
        if role := role_for(request, user, item.id):
            record = {"id": item.id, "name": item.name, "role": role}
            if projects.settings.mode == "local":
                record["path"] = str(item.path)
            records.append(record)
    return {
        "projects": records,
        "default": projects.default or (records[0]["id"] if records else None),
        "mode": projects.settings.mode,
    }


@router.post("/projects", status_code=201)
def register_project(
    body: OpenProject, user: CurrentUser, projects: Annotated[ProjectRegistry, Depends(registry)]
) -> dict:
    if projects.settings.mode != "local":
        if body.path is not None:
            raise HTTPException(403, "Opening projects by path is only available in local mode.")
        if not user.admin:
            raise HTTPException(403, "Server admin access is required.")
        if body.name is None:
            raise HTTPException(400, "A project name is required.")
        project = projects.create(body.name, body.template, author=user.username)
        return {"id": project.id, "name": project.name, "role": "admin"}
    if body.path is None:
        raise HTTPException(400, "A repository path is required.")
    try:
        return asdict(projects.register(body.path))
    except (RuntimeError, OSError, ValueError) as exc:
        raise HTTPException(400, str(exc)) from exc
