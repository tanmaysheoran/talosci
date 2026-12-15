"""Authentication dependencies and same-origin session endpoints."""

from typing import Annotated

from fastapi import APIRouter, Depends, HTTPException, Request, Response
from pydantic import BaseModel, Field
from starlette.requests import HTTPConnection

from talos_ci.cad_tools import cad_capabilities
from talos_ci.server.accounts import ROLE_LEVELS, SESSION_SECONDS, User

router = APIRouter(prefix="/api", tags=["auth"])
account_router = APIRouter(prefix="/api", tags=["auth"])
COOKIE = "talos_session"
WRITE_HEADER = "X-Talos-Request"


def authenticate(connection: HTTPConnection) -> User | None:
    accounts = connection.app.state.accounts
    if accounts is None:
        return User("local", admin=True)
    scheme, _, token = connection.headers.get("authorization", "").partition(" ")
    if scheme and (scheme.lower() != "bearer" or not token):
        return None
    return accounts.identify(connection.cookies.get(COOKIE), token or None)


def require_user(request: Request) -> User:
    if request.state.user is None:
        raise HTTPException(401, "Log in to continue.")
    return request.state.user


CurrentUser = Annotated[User, Depends(require_user)]


def role_for(connection: HTTPConnection, user: User, repo: str) -> str | None:
    accounts = connection.app.state.accounts
    return "admin" if accounts is None else accounts.role(user, repo)


def require_repo_role(connection: HTTPConnection, user: User, repo: str, required: str) -> str:
    role = role_for(connection, user, repo)
    if role is None or ROLE_LEVELS[role] < ROLE_LEVELS[required]:
        raise HTTPException(403, f"Project {required} access is required.")
    return role


def require_admin(user: CurrentUser) -> User:
    if not user.admin:
        raise HTTPException(403, "Server admin access is required.")
    return user


ServerAdmin = Annotated[User, Depends(require_admin)]


class Login(BaseModel):
    username: str = Field(min_length=1, max_length=64)
    password: str = Field(min_length=1, max_length=1024)
    token_label: str | None = Field(default=None, min_length=1, max_length=128)


def _session_capabilities(request: Request) -> dict:
    pool = getattr(request.app.state, "worker_pool", None)
    mode = getattr(request.app.state.projects.settings, "worker_execution_mode", "hybrid")
    return {
        "docker": getattr(request.app.state, "docker_capability", {"enabled": False, "available": False}),
        "cad": cad_capabilities(),
        "workers": pool.online_summary(mode) if pool is not None else {"mode": mode, "online": 0, "docker_online": 0},
    }


@router.get("/session")
def session(request: Request, user: CurrentUser) -> dict:
    return {
        "user": user,
        "mode": request.app.state.projects.settings.mode,
        "capabilities": _session_capabilities(request),
    }


@account_router.post("/session")
def login(body: Login, request: Request, response: Response) -> dict:
    accounts = request.app.state.accounts
    user = accounts.verify(body.username, body.password)
    if user is None:
        raise HTTPException(401, "Invalid username or password.")
    if body.token_label is not None:
        return accounts.issue_token(user.username, body.token_label)
    previous = request.cookies.get(COOKIE)
    if previous:
        accounts.delete_session(previous)
    secret = accounts.session(user)
    secure_cookie = (request.headers.get("x-forwarded-proto") or request.url.scheme) == "https"
    response.set_cookie(COOKIE, secret, max_age=SESSION_SECONDS, httponly=True,
                        samesite="lax", secure=secure_cookie)
    return {
        "user": user,
        "mode": "server",
        "capabilities": _session_capabilities(request),
    }


class ProfileUpdate(BaseModel):
    display_name: str | None = Field(default=None, max_length=128)
    email: str | None = Field(default=None, max_length=254)


@account_router.patch("/account/profile")
def update_profile(body: ProfileUpdate, request: Request, user: CurrentUser) -> dict:
    accounts = request.app.state.accounts
    if accounts is None:
        raise HTTPException(404, "Server accounts are unavailable in local mode.")
    try:
        updated = accounts.update_profile(user.username, body.display_name, body.email)
    except ValueError as exc:
        raise HTTPException(400, str(exc)) from exc
    return {"user": updated}


@account_router.delete("/session")
def logout(request: Request, response: Response, user: CurrentUser) -> dict:
    if secret := request.cookies.get(COOKIE):
        request.app.state.accounts.delete_session(secret)
    response.delete_cookie(COOKIE)
    return {"ok": True}
