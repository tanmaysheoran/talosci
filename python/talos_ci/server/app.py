"""Application factory for the local workbench and hosted Talos server."""

import asyncio
import html
from contextlib import asynccontextmanager
from importlib.metadata import entry_points
from pathlib import Path
from time import perf_counter
from urllib.parse import urlsplit

from fastapi import FastAPI, HTTPException, Request
from fastapi.responses import FileResponse, HTMLResponse, JSONResponse, Response
from fastapi.staticfiles import StaticFiles
from starlette.concurrency import run_in_threadpool

from talos_ci import __version__
from talos_ci._native import StorageDurabilityError
from talos_ci.server import (
    admin,
    auth,
    files,
    formats,
    mesh_merge_routes,
    mesh_merges,
    models,
    projects,
    pulls,
    references,
    repos,
    runs,
    security,
    sso,
    sync,
    uploads,
    workers_api,
    writes,
)
from talos_ci.server.plugin_routes import mount_plugins
from talos_ci.server.settings import ServerSettings
from talos_ci.server.storage_errors import storage_failure_response
from talos_ci.workers.docker_runner import cleanup_orphaned_containers, probe_docker


def create_app(
    settings: ServerSettings | Path | str = ".",
    *,
    static_dir: Path | str | None = None,
) -> FastAPI:
    if not isinstance(settings, ServerSettings):
        settings = (
            ServerSettings(initial_project=settings, initial_project_explicit=True, static_dir=static_dir)
            if static_dir is not None else ServerSettings(initial_project=settings, initial_project_explicit=True)
        )

    @asynccontextmanager
    async def lifespan(app: FastAPI):
        app.state.jobs.bind_loop(asyncio.get_running_loop())
        app.state.jobs.recover(app.state.projects)
        mesh_merges.reconcile_pending_merges_on_startup(app.state.projects)
        if settings.allow_docker_workers and app.state.docker_capability.get("available"):
            cleanup_orphaned_containers()

        async def _reap_loop() -> None:
            while True:
                await asyncio.sleep(15.0)
                try:
                    app.state.worker_pool.reap_expired_leases(app.state.jobs, app.state.projects)
                except (OSError, RuntimeError, ValueError):
                    pass

        reaper = asyncio.create_task(_reap_loop())
        try:
            yield
        finally:
            reaper.cancel()
            await app.state.jobs.shutdown()

    app = FastAPI(title="TalosCI Workbench API", version=__version__, lifespan=lifespan,
                  docs_url=None, redoc_url=None, openapi_url=None)
    app.add_exception_handler(StorageDurabilityError, storage_failure_response)
    app.state.accounts = None
    if settings.mode == "server":
        providers = entry_points(group="talos_ci.auth_providers", name=settings.auth_provider)
        if len(providers) != 1:
            raise ValueError(f"Expected one auth provider for {settings.auth_provider!r}.")
        app.state.accounts = next(iter(providers)).load()(settings.data_dir)
    app.state.projects = projects.ProjectRegistry(settings)
    pool_db = (
        Path(settings.data_dir).resolve() / "workers.sqlite"
        if settings.data_dir is not None
        else Path(settings.projects_file).resolve().parent / "workers.sqlite"
    )
    app.state.worker_pool = workers_api.WorkerPoolStore(
        pool_db, lease_ttl_s=settings.worker_lease_ttl_s
    )
    app.state.jobs = runs.JobManager(
        docker_concurrency=settings.docker_concurrency,
        worker_pool=app.state.worker_pool,
    )
    app.state.docker_capability = probe_docker(settings)
    app.state.rate_limiter = security.SlidingWindowRateLimiter()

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
        if settings.rate_limit_enabled:
            ip = security.client_ip(request)
            if (path == "/api/session" and request.method == "POST") or path.startswith("/api/auth/"):
                ok, retry = app.state.rate_limiter.allow(ip, "auth", limit=30, window_s=60.0)
                if not ok:
                    return JSONResponse(
                        {"detail": "Too many authentication requests; retry shortly."},
                        status_code=429,
                        headers={"Retry-After": str(retry)},
                    )
            elif request.method == "POST" and path.endswith(("/uploads", "/studies")):
                ok, retry = app.state.rate_limiter.allow(ip, "heavy_write", limit=120, window_s=60.0)
                if not ok:
                    return JSONResponse(
                        {"detail": "Rate limit exceeded; retry shortly."},
                        status_code=429,
                        headers={"Retry-After": str(retry)},
                    )
        if path.split("/", 2)[1] not in {"api", "v1"} or path == "/api/health":
            response = await call_next(request)
            security.apply_security_headers(request, response)
            return response
        login = path == "/api/session" and request.method == "POST"
        public_auth = path.startswith("/api/auth/")
        worker_secret_ok = (
            path.startswith("/api/workers")
            and bool(settings.worker_secret)
            and request.headers.get(workers_api.WORKER_SECRET_HEADER) == settings.worker_secret
        )
        started = perf_counter()
        request.state.user = await run_in_threadpool(auth.authenticate, request)
        if settings.transfer_capabilities:
            request.state.authentication_seconds = perf_counter() - started
        if request.state.user is None and not (login or public_auth or worker_secret_ok):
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
        security.apply_security_headers(request, response)
        return response

    app.include_router(auth.router)
    app.include_router(sso.router)
    app.include_router(projects.router)
    app.include_router(repos.router)
    app.include_router(files.router)
    app.include_router(formats.router)
    app.include_router(runs.router)
    app.include_router(writes.router)
    app.include_router(mesh_merge_routes.router)
    app.include_router(references.router)
    app.include_router(uploads.router)
    app.include_router(models.router)
    app.include_router(pulls.router)
    app.include_router(workers_api.router)
    if settings.mode == "server":
        app.include_router(auth.account_router)
        app.include_router(admin.router)
        if settings.transfer_capabilities:
            from talos_ci.server import transfer_api

            if transfer_api.capabilities(settings):
                app.include_router(transfer_api.router)
        app.include_router(sync.router)
    mount_plugins(app)

    dist = Path(settings.static_dir or Path(__file__).resolve().parents[3] / "web" / "dist")
    if (dist / "index.html").is_file():
        if (dist / "assets").is_dir():
            app.mount("/assets", StaticFiles(directory=dist / "assets"), name="assets")

        @app.get("/{path:path}", include_in_schema=False)
        def serve_spa(path: str, request: Request) -> Response:
            if path.split("/", 1)[0] in {"api", "ws", "v1"}:
                raise HTTPException(404, "Route not found.")
            if path in {"favicon.svg", "robots.txt"} and (dist / path).is_file():
                return FileResponse(dist / path)
            root_path = request.scope.get("root_path", "").rstrip("/")
            base_href = html.escape(f"{root_path}/", quote=True)
            index_html = (dist / "index.html").read_text(encoding="utf-8")
            base_tag = f'<base href="{base_href}" />'
            if "<head>" in index_html:
                rendered = index_html.replace("<head>", f"<head>\n    {base_tag}", 1)
            else:
                rendered = f"{base_tag}\n{index_html}"
            return HTMLResponse(rendered)

    return app
