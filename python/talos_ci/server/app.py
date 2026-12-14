"""Application factory for the local workbench and hosted Talos server."""

from contextlib import asynccontextmanager
from importlib.metadata import entry_points
from pathlib import Path
from urllib.parse import urlsplit

from fastapi import FastAPI, HTTPException, Request
from fastapi.responses import FileResponse, JSONResponse
from fastapi.staticfiles import StaticFiles
from starlette.concurrency import run_in_threadpool

from talos_ci.server import admin, auth, files, projects, repos, runs, sync, writes
from talos_ci.server.settings import ServerSettings


def create_app(
    settings: ServerSettings | Path | str = ".",
    *,
    static_dir: Path | str | None = None,
) -> FastAPI:
    if not isinstance(settings, ServerSettings):
        settings = (
            ServerSettings(initial_project=settings, static_dir=static_dir)
            if static_dir is not None else ServerSettings(initial_project=settings)
        )

    @asynccontextmanager
    async def lifespan(app: FastAPI):
        yield
        await app.state.jobs.wait()

    app = FastAPI(title="TalosCI Workbench API", version="0.1.0", lifespan=lifespan,
                  docs_url=None, redoc_url=None, openapi_url=None)
    app.state.accounts = None
    if settings.mode == "server":
        providers = entry_points(group="talos_ci.auth_providers", name=settings.auth_provider)
        if len(providers) != 1:
            raise ValueError(f"Expected one auth provider for {settings.auth_provider!r}.")
        app.state.accounts = next(iter(providers)).load()(settings.data_dir)
    app.state.projects = projects.ProjectRegistry(settings)
    app.state.jobs = runs.JobManager()

    @app.get("/api/health")
    def health() -> dict:
        return {"ok": True}

    @app.middleware("http")
    async def authorize(request: Request, call_next):
        if settings.mode == "local":
            host = urlsplit("//" + request.headers.get("host", "")).hostname
            if host not in settings.local_hosts:
                return JSONResponse({"detail": "Invalid local workbench host."}, status_code=400)
        path = request.url.path
        if path.split("/", 2)[1] not in {"api", "v1"} or path == "/api/health":
            return await call_next(request)
        login = path == "/api/session" and request.method == "POST"
        request.state.user = await run_in_threadpool(auth.authenticate, request)
        if request.state.user is None and not login:
            return JSONResponse({"detail": "Log in to continue."}, status_code=401)
        if request.method not in {"GET", "HEAD", "OPTIONS"}:
            bearer = (
                settings.accounts_enabled
                and request.headers.get("Authorization", "").lower().startswith("bearer ")
            )
            if (login or not bearer) and request.headers.get(auth.WRITE_HEADER) != "1":
                return JSONResponse({"detail": f"{auth.WRITE_HEADER} is required."}, status_code=403)
            origin = request.headers.get("Origin")
            if origin and urlsplit(origin).netloc != request.headers.get("Host"):
                return JSONResponse({"detail": "Write requests must use the same origin."}, status_code=403)
        response = await call_next(request)
        response.headers.setdefault("Cache-Control", "no-store")
        return response

    app.include_router(auth.router)
    app.include_router(projects.router)
    app.include_router(repos.router)
    app.include_router(files.router)
    app.include_router(runs.router)
    app.include_router(writes.router)
    if settings.mode == "server":
        app.include_router(auth.account_router)
        app.include_router(admin.router)
        app.include_router(sync.router)

    dist = Path(settings.static_dir or Path(__file__).resolve().parents[3] / "web" / "dist")
    if (dist / "index.html").is_file():
        if (dist / "assets").is_dir():
            app.mount("/assets", StaticFiles(directory=dist / "assets"), name="assets")

        @app.get("/{path:path}", include_in_schema=False)
        def serve_spa(path: str) -> FileResponse:
            if path.split("/", 1)[0] in {"api", "ws", "v1"}:
                raise HTTPException(404, "Route not found.")
            if path in {"demo-data.json", "favicon.svg"} and (dist / path).is_file():
                return FileResponse(dist / path)
            return FileResponse(dist / "index.html")

    return app
