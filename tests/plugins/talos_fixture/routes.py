from fastapi import APIRouter, Request
from talos_ci.server.auth import CurrentUser, require_repo_role

router = APIRouter(prefix="/api/repos/{repo}/fixture")


@router.get("/ping")
def ping(repo: str) -> dict:
    return {"repo": repo}


@router.post("/write")
def write(repo: str, request: Request, user: CurrentUser) -> dict:
    return {"role": require_repo_role(request, user, repo, "write")}
