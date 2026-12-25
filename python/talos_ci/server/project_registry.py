from __future__ import annotations

import json
from contextlib import nullcontext
from dataclasses import asdict, dataclass
from hashlib import sha256
from pathlib import Path
from tempfile import NamedTemporaryFile, TemporaryDirectory
from threading import RLock

from fastapi import HTTPException

from talos_ci._native import StorageDurabilityError
from talos_ci.server.accounts import NAME
from talos_ci.server.project_files import repository_present
from talos_ci.server.settings import ServerSettings
from talos_ci.templates import Template, copy_template, template_path
from talos_ci.vcs import TalosRepository

registry_lock = RLock()
active_requests: dict[Path, int] = {}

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
            initial = Path(settings.initial_project).expanduser()
            with registry_lock:
                try:
                    root = initial.resolve(strict=True)
                except (OSError, RuntimeError):
                    return
                records = self.list()
                if root.is_file():
                    root = root.parent
                registered = {project.path for project in records}
                removed = set() if settings.initial_project_explicit else self._read_removed()
                for candidate in (root, *root.parents):
                    key = _project_id(candidate)
                    marker = candidate / ".talos"
                    if candidate in registered or key in removed or marker.exists() or marker.is_symlink():
                        if (candidate in registered or key not in removed) and repository_present(candidate):
                            if candidate not in registered:
                                self.register(candidate)
                            self.default = key
                        break

    @property
    def _removed_file(self) -> Path:
        return self.settings.projects_file.with_suffix(".removed.json")

    def _read_removed(self) -> set[str]:
        try:
            return set(json.loads(self._removed_file.read_text()))
        except FileNotFoundError:
            return set()

    @staticmethod
    def _save(dest: Path, data: list) -> None:
        dest.parent.mkdir(parents=True, exist_ok=True)
        tmp = None
        try:
            with NamedTemporaryFile(mode="w", dir=dest.parent, delete=False) as handle:
                tmp = Path(handle.name)
                json.dump(data, handle, default=str, indent=2)
            tmp.replace(dest)
        finally:
            if tmp is not None:
                tmp.unlink(missing_ok=True)

    def list(self) -> list[Project]:
        if self.settings.data_dir is not None:
            root = self.settings.data_dir.resolve() / "repos"
            return [
                Project(path.name, path.name, path) for path in sorted(root.iterdir())
                if NAME.fullmatch(path.name) and not path.is_symlink() and (path / ".talos").is_dir()
            ] if root.is_dir() else []
        with registry_lock:
            try:
                records = json.loads(self.settings.projects_file.read_text())
            except FileNotFoundError:
                return []
            return [Project(row["id"], row["name"], Path(row["path"])) for row in records]

    def register(self, path: str | Path) -> Project:
        if self.settings.mode != "local":
            raise HTTPException(403, "Opening projects by path is only available in local mode.")
        with registry_lock:
            start = Path(path).expanduser().resolve(strict=True)
            root = TalosRepository.open(start).root.resolve()
            project = Project(_project_id(root), root.name, root)
            records = [project, *(item for item in self.list() if item.id != project.id)]
            self._save(self.settings.projects_file, [asdict(item) for item in records])
        return project

    def remove(self, project_id: str) -> None:
        with registry_lock:
            records = [asdict(item) for item in self.list() if item.id != project_id]
            self._save(self._removed_file, sorted(self._read_removed() | {project_id}))
            self._save(self.settings.projects_file, records)
            if self.default == project_id:
                self.default = None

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
        with registry_lock:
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
        with registry_lock if self.settings.mode == "local" else nullcontext():
            for project in self.list():
                if project.id == project_id:
                    return open_project(project)
            raise HTTPException(404, "Project not found.")


def open_project(project: Project) -> TalosRepository:
    if not repository_present(project.path):
        raise HTTPException(404, "Project is no longer available.")
    try:
        repo = TalosRepository.open(project.path)
    except StorageDurabilityError:
        raise
    except RuntimeError as exc:
        raise HTTPException(404, "Project is no longer available.") from exc
    if repo.root != project.path:
        raise HTTPException(404, "Project is no longer available.")
    return repo


def _project_id(root: Path) -> str:
    return sha256(str(root).encode()).hexdigest()[:24]


def write_project_meta(root: Path, meta: dict) -> None:
    meta_path = root / ".talos" / "workbench" / "project.json"
    meta_path.parent.mkdir(parents=True, exist_ok=True)
    meta_path.write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")
