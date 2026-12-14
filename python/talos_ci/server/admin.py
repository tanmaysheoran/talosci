"""Server administration and ATR usage derived from repository ledgers."""

import sqlite3
from collections import defaultdict
from typing import Literal

from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from talos_ci.server.auth import CurrentUser, ServerAdmin, require_repo_role
from talos_ci.vcs import TalosRepository

router = APIRouter(prefix="/api/admin", tags=["admin"])


def account_store(request: Request):
    accounts = request.app.state.accounts
    if accounts is None:
        raise HTTPException(404, "Server accounts are unavailable in local mode.")
    return accounts


def usage(request: Request) -> tuple[dict[str, float], dict[str, float]]:
    users: dict[str, float] = defaultdict(float)
    repos = {}
    for project in request.app.state.projects.list():
        rows = TalosRepository.open(project.path).audit_usage()
        repos[project.id] = sum(rows.values())
        for user, cost in rows.items():
            users[user] += cost
    return dict(users), repos


class AddUser(BaseModel):
    username: str
    password: str
    admin: bool = False


class Token(BaseModel):
    label: str = Field(min_length=1, max_length=128)


class Member(BaseModel):
    username: str
    role: Literal["read", "write", "admin"]


class Quota(BaseModel):
    scope: Literal["user", "repo"]
    name: str
    atr_units: float | None = Field(ge=0, allow_inf_nan=False)


@router.get("/users")
def users(request: Request, user: ServerAdmin) -> dict:
    with account_store(request).connect() as db:
        return {"users": [
            {"username": row["username"], "admin": bool(row["admin"])}
            for row in db.execute("SELECT username, admin FROM users ORDER BY username")
        ]}


@router.post("/users", status_code=201)
def add_user(body: AddUser, request: Request, user: ServerAdmin):
    try:
        return account_store(request).add_user(body.username, body.password, admin=body.admin)
    except ValueError as exc:
        raise HTTPException(400, str(exc)) from exc


@router.get("/tokens")
def tokens(request: Request, user: CurrentUser) -> dict:
    with account_store(request).connect() as db:
        rows = db.execute(
            "SELECT id, username, label, created FROM tokens WHERE username = ? OR ? ORDER BY created DESC",
            (user.username, user.admin),
        )
        return {"tokens": [dict(row) for row in rows]}


@router.post("/tokens", status_code=201)
def issue_token(body: Token, request: Request, user: CurrentUser) -> dict:
    return account_store(request).issue_token(user.username, body.label)


@router.delete("/tokens/{token_id}")
def revoke_token(token_id: str, request: Request, user: CurrentUser) -> dict:
    with account_store(request).connect() as db:
        cursor = db.execute(
            "DELETE FROM tokens WHERE id = ? AND (username = ? OR ?)",
            (token_id, user.username, user.admin),
        )
        if not cursor.rowcount:
            raise HTTPException(404, "Token not found.")
    return {"ok": True}


@router.get("/repos/{repo}/members")
def members(repo: str, request: Request, user: CurrentUser) -> dict:
    require_repo_role(request, user, repo, "admin")
    request.app.state.projects.open(repo)
    with account_store(request).connect() as db:
        return {"members": [dict(row) for row in db.execute(
            "SELECT username, role FROM repo_members WHERE repo = ? ORDER BY username", (repo,)
        )]}


@router.put("/repos/{repo}/members")
def set_member(repo: str, body: Member, request: Request, user: CurrentUser) -> dict:
    require_repo_role(request, user, repo, "admin")
    request.app.state.projects.open(repo)
    try:
        with account_store(request).connect() as db:
            db.execute(
                "INSERT INTO repo_members VALUES (?, ?, ?) "
                "ON CONFLICT(repo, username) DO UPDATE SET role = excluded.role",
                (repo, body.username, body.role),
            )
    except sqlite3.IntegrityError as exc:
        raise HTTPException(404, "User not found.") from exc
    return {"ok": True}


@router.delete("/repos/{repo}/members")
def remove_member(repo: str, username: str, request: Request, user: CurrentUser) -> dict:
    require_repo_role(request, user, repo, "admin")
    with account_store(request).connect() as db:
        db.execute("DELETE FROM repo_members WHERE repo = ? AND username = ?", (repo, username))
    return {"ok": True}


@router.get("/usage")
def get_usage(request: Request, user: ServerAdmin) -> dict:
    accounts = account_store(request)
    users, repos = usage(request)
    with accounts.connect() as db:
        quotas = [dict(row) for row in db.execute("SELECT * FROM quotas ORDER BY scope, name")]
    return {"users": users, "repos": repos, "quotas": quotas}


@router.put("/usage")
def set_quota(body: Quota, request: Request, user: ServerAdmin) -> dict:
    with account_store(request).connect() as db:
        if body.atr_units is None:
            db.execute("DELETE FROM quotas WHERE scope = ? AND name = ?", (body.scope, body.name))
        else:
            db.execute(
                "INSERT INTO quotas VALUES (?, ?, ?) "
                "ON CONFLICT(scope, name) DO UPDATE SET atr_units = excluded.atr_units",
                (body.scope, body.name, body.atr_units),
            )
    return {"ok": True}
