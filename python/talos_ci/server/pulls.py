"""Pull Requests, design review approvals, 3D-pinned comments, auto-CI policy, and repo webhooks API."""

from __future__ import annotations

import shutil
from datetime import UTC, datetime
from typing import Any, Literal

from fastapi import APIRouter, HTTPException, Query, Request
from pydantic import BaseModel, Field

from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.collab_store import CollabStore
from talos_ci.server.projects import Repository
from talos_ci.server.runs import JobManager, RunRequest, check_worker_policy
from talos_ci.server.webhooks import (
    schedule_repo_webhooks,
)
from talos_ci.server.workspaces import (
    branch_name,
    branch_tip,
    initialize_workspace,
    protect_branch,
    publish_snapshot,
    release_workspace,
    repo_lock,
    safe_path,
)
from talos_ci.server.writes import merge_root
from talos_ci.vcs import TalosRepository

from .collab_settings import _collab, settings_router

router = APIRouter(prefix="/api/repos/{repo}", tags=["pulls"])


class CreatePrRequest(BaseModel):
    title: str = Field(min_length=1, max_length=240)
    description: str = Field(default="", max_length=16_000)
    source_branch: str = Field(min_length=1, max_length=128)
    target_branch: str = Field(default="main", min_length=1, max_length=128)


class UpdatePrRequest(BaseModel):
    title: str | None = Field(default=None, min_length=1, max_length=240)
    description: str | None = Field(default=None, max_length=16_000)
    state: Literal["open", "closed"] | None = None


class CreateReviewRequest(BaseModel):
    state: Literal["approved", "changes_requested", "commented"]
    body: str = Field(default="", max_length=16_000)


class CommentAnchor(BaseModel):
    kind: Literal["3d", "line"] = "3d"
    point_mm: tuple[float, float, float] | None = None
    line: int | None = None


class CreateCommentRequest(BaseModel):
    body: str = Field(min_length=1, max_length=16_000)
    path: str | None = Field(default=None, max_length=512)
    anchor: CommentAnchor | None = None


class MergePrRequest(BaseModel):
    admin_override: bool = False


def _try_trigger_auto_ci(
    request: Request,
    repo: str,
    repository: TalosRepository,
    *,
    branch: str,
    snapshot_id: str | None,
    profile: str,
    actor: str,
    title: str,
) -> dict[str, Any] | None:
    if not snapshot_id:
        return None
    from talos_ci.pipeline.schema import load_snapshot_pipeline_config

    cfg = load_snapshot_pipeline_config(repository, snapshot_id)
    if cfg is None:
        return None
    eff_profile = profile if profile in cfg.profiles else (min(cfg.profiles) if cfg.profiles else "fast")
    settings = request.app.state.projects.settings
    hosted = settings.mode != "local"
    docker_policy = getattr(request.app.state, "docker_capability", None)
    try:
        check_worker_policy(cfg, eff_profile, hosted=hosted, docker_policy=docker_policy)
    except HTTPException:
        return None
    manager: JobManager = request.app.state.jobs
    body = RunRequest(profile=eff_profile, rev=snapshot_id, actor_type="ci")
    return manager.start(
        repo,
        repository.root,
        body,
        actor,
        snapshot_id,
        None,
        working=False,
        hosted=hosted,
        kind="ci",
        title=title,
        work_dir=settings.effective_work_dir,
        docker_policy=docker_policy,
    )


def on_branch_updated(
    request: Request,
    repo: str,
    repository: TalosRepository,
    *,
    branch: str,
    snapshot_id: str,
    actor: str,
) -> None:
    """Refresh open PR head snapshots for `branch` and trigger auto-CI if enabled by repo policy."""
    store = _collab(repository)
    policy = store.get_policy()
    open_prs = store.open_prs_for_branch(branch)
    triggered_run: dict[str, Any] | None = None
    if open_prs and policy["auto_ci_on_pr"]:
        triggered_run = _try_trigger_auto_ci(
            request,
            repo,
            repository,
            branch=branch,
            snapshot_id=snapshot_id,
            profile=policy["auto_ci_profile"],
            actor=actor,
            title=f"PR check · {branch}",
        )
    elif not open_prs and policy["auto_ci_on_push"]:
        _try_trigger_auto_ci(
            request,
            repo,
            repository,
            branch=branch,
            snapshot_id=snapshot_id,
            profile=policy["auto_ci_profile"],
            actor=actor,
            title=f"Push check · {branch}",
        )
    for pr in open_prs:
        updates: dict[str, Any] = {"head_snapshot": snapshot_id, "latest_run_id": None}
        if triggered_run is not None:
            updates["latest_run_id"] = triggered_run["id"]
        store.update_pr(pr["number"], **updates)


def _enrich_pr(
    request: Request,
    repository: TalosRepository,
    store: CollabStore,
    pr: dict[str, Any],
    *,
    include_threads: bool = False,
) -> dict[str, Any]:
    policy = store.get_policy()
    head_tip = branch_tip(repository, pr["source_branch"]) or pr["head_snapshot"]
    base_tip = branch_tip(repository, pr["target_branch"]) or pr["base_snapshot"]

    review_sum = store.review_summary(pr["number"], head_tip)
    run_store = request.app.state.jobs.store(repository.root)
    latest_run = run_store.get_run(pr["latest_run_id"]) if pr.get("latest_run_id") else None

    if latest_run and latest_run.get("rev") != head_tip:
        latest_run = None
    rewrites = repository.rewrite_info(head_tip) if head_tip else []
    gate_summary: dict[str, int] | None = None
    gates_ok: bool | None = None
    if latest_run is not None:
        if latest_run["state"] == "completed":
            gates_ok = bool(latest_run.get("passed"))
        elif latest_run["state"] in {"failed", "cancelled", "interrupted"}:
            gates_ok = False
    elif head_tip and not any(r["validation_required"] for r in rewrites):
        try:
            snap = repository.get_snapshot(head_tip)["snapshot"]
            gate_summary = snap.get("gate_summary")
            if isinstance(gate_summary, dict):
                gates_ok = (int(gate_summary.get("failed", 0)) == 0
                            and int(gate_summary.get("passed", 0)) > 0)
        except RuntimeError:
            pass

    blockers: list[str] = []
    if pr["state"] != "open":
        blockers.append(f"Pull request is {pr['state']}.")
    if review_sum["changes_requested"]:
        blockers.append(f"Changes requested by {', '.join(review_sum['changes_requested'])}.")
    req_appr = int(policy["required_approvals"])
    if review_sum["approval_count"] < req_appr:
        blockers.append(f"Requires {req_appr} approval(s) ({review_sum['approval_count']} given).")
    if policy["require_passing_gates"] and gates_ok is not True:
        blockers.append("Required CI gates have not passed on the latest revision.")

    out = {
        **pr,
        "head_snapshot": head_tip,
        "base_snapshot": base_tip,
        "review_summary": review_sum,
        "latest_run": latest_run,
        "gate_summary": gate_summary,
        "gates_passed": gates_ok,
        "rewrites": rewrites,
        "policy": policy,
        "mergeable": len(blockers) == 0,
        "blockers": blockers,
    }
    if include_threads:
        out["reviews"] = store.list_reviews(pr["number"])
        out["comments"] = store.list_comments(pr["number"])
    return out


@router.get("/pulls")
def list_pulls(
    repo: str,
    repository: Repository,
    request: Request,
    state: str = Query(default="open"),
) -> dict[str, Any]:
    store = _collab(repository)
    prs = store.list_prs(state=state)
    return {
        "pulls": [_enrich_pr(request, repository, store, pr) for pr in prs],
        "open_count": len(store.list_prs(state="open")),
        "policy": store.get_policy(),
    }


@router.post("/pulls", status_code=201)
def create_pull(
    repo: str,
    body: CreatePrRequest,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    require_repo_role(request, user, repo, "write")
    source_branch = branch_name(body.source_branch)
    target_branch = branch_name(body.target_branch)
    if source_branch == target_branch:
        raise HTTPException(400, "Source and target branches must be different.")
    head_snap = branch_tip(repository, source_branch)
    base_snap = branch_tip(repository, target_branch)
    if head_snap is None:
        raise HTTPException(404, f"Source branch '{source_branch}' not found or has no snapshots.")
    if base_snap is None:
        raise HTTPException(404, f"Target branch '{target_branch}' not found or has no snapshots.")

    store = _collab(repository)
    pr = store.create_pr(
        title=body.title.strip(),
        description=body.description.strip(),
        source_branch=source_branch,
        target_branch=target_branch,
        author=user.username,
        head_snapshot=head_snap,
        base_snapshot=base_snap,
    )

    policy = store.get_policy()
    if policy["auto_ci_on_pr"]:
        run = _try_trigger_auto_ci(
            request,
            repo,
            repository,
            branch=source_branch,
            snapshot_id=head_snap,
            profile=policy["auto_ci_profile"],
            actor=user.username,
            title=f"PR #{pr['number']} · {source_branch}",
        )
        if run is not None:
            pr = store.update_pr(pr["number"], latest_run_id=run["id"]) or pr

    schedule_repo_webhooks(
        repository.root,
        repo,
        "pr.opened",
        {
            "summary": f"PR #{pr['number']} opened by {user.username}: {pr['title']}",
            "fields": {
                "PR": f"#{pr['number']}",
                "Branches": f"{source_branch} -> {target_branch}",
                "Author": user.username,
            },
        },
        loop=request.app.state.jobs._loop,
    )
    return _enrich_pr(request, repository, store, pr, include_threads=True)


@router.get("/pulls/{number}")
def get_pull(
    repo: str,
    number: int,
    repository: Repository,
    request: Request,
) -> dict[str, Any]:
    store = _collab(repository)
    pr = store.get_pr(number)
    if pr is None:
        raise HTTPException(404, f"Pull request #{number} not found.")
    return _enrich_pr(request, repository, store, pr, include_threads=True)


@router.patch("/pulls/{number}")
def update_pull(
    repo: str,
    number: int,
    body: UpdatePrRequest,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    require_repo_role(request, user, repo, "write")
    store = _collab(repository)
    pr = store.get_pr(number)
    if pr is None:
        raise HTTPException(404, f"Pull request #{number} not found.")
    if pr["state"] == "merged" and body.state is not None:
        raise HTTPException(409, "Cannot change state of an already merged pull request.")
    updates: dict[str, Any] = {}
    if body.title is not None:
        updates["title"] = body.title.strip()
    if body.description is not None:
        updates["description"] = body.description.strip()
    if body.state is not None:
        updates["state"] = body.state
    updated = store.update_pr(number, **updates)
    return _enrich_pr(request, repository, store, updated or pr, include_threads=True)


@router.post("/pulls/{number}/reviews", status_code=201)
def create_review(
    repo: str,
    number: int,
    body: CreateReviewRequest,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    require_repo_role(request, user, repo, "read")
    store = _collab(repository)
    pr = store.get_pr(number)
    if pr is None:
        raise HTTPException(404, f"Pull request #{number} not found.")
    head_snap = branch_tip(repository, pr["source_branch"]) or pr["head_snapshot"]
    review = store.add_review(
        number,
        reviewer=user.username,
        state=body.state,
        body=body.body.strip(),
        snapshot_id=head_snap,
    )
    schedule_repo_webhooks(
        repository.root,
        repo,
        "pr.reviewed",
        {
            "summary": f"{user.username} submitted '{body.state}' on PR #{number}: {pr['title']}",
            "fields": {"PR": f"#{number}", "Reviewer": user.username, "Decision": body.state},
        },
        loop=request.app.state.jobs._loop,
    )
    return {"review": review, "pull": _enrich_pr(request, repository, store, pr, include_threads=True)}


@router.post("/pulls/{number}/comments", status_code=201)
def create_comment(
    repo: str,
    number: int,
    body: CreateCommentRequest,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    require_repo_role(request, user, repo, "read")
    store = _collab(repository)
    pr = store.get_pr(number)
    if pr is None:
        raise HTTPException(404, f"Pull request #{number} not found.")
    comment = store.add_comment(
        number,
        author=user.username,
        body=body.body.strip(),
        path=body.path,
        anchor=body.anchor.model_dump(exclude_none=True) if body.anchor else None,
    )
    return {"comment": comment}


@router.post("/pulls/{number}/merge")
def merge_pull(
    repo: str,
    number: int,
    body: MergePrRequest,
    repository: Repository,
    request: Request,
    user: CurrentUser,
) -> dict[str, Any]:
    role = require_repo_role(request, user, repo, "write")
    store = _collab(repository)
    pr = store.get_pr(number)
    if pr is None:
        raise HTTPException(404, f"Pull request #{number} not found.")
    if pr["state"] != "open":
        raise HTTPException(409, f"Pull request #{number} is already {pr['state']}.")

    enriched = _enrich_pr(request, repository, store, pr)
    can_override = body.admin_override and (role == "admin" or user.admin)
    if not enriched["mergeable"] and not can_override:
        raise HTTPException(409, "Cannot merge pull request: " + "; ".join(enriched["blockers"]))

    target = branch_name(pr["target_branch"])
    protect_branch(target, role)
    location = merge_root(repository, target)
    with repo_lock(repository):
        if location.exists():
            raise HTTPException(409, "Another merge is already pending on the target branch.")
        parent = branch_tip(repository, target)
        source = branch_tip(repository, pr["source_branch"])
        if parent is None or source is None:
            raise HTTPException(404, "Source or target branch has no snapshots.")
        try:
            for entry in repository.snapshot_tree(source)["entries"]:
                safe_path(repository.root, entry["path"])
        except (RuntimeError, ValueError) as exc:
            raise HTTPException(422, str(exc)) from exc

        scratch_path = location / "worktree"
        scratch_path.mkdir(parents=True)
        try:
            scratch = initialize_workspace(repository, scratch_path, parent, branch=target)
            report = scratch.merge(source, author=user.commit_author)
            if report["status"] == "conflict":
                raise HTTPException(
                    409,
                    f"Merge conflict in {len(report.get('conflicts', []))} file(s); resolve via Compare/Branches merge.",
                )
            merged_snap = report.get("snapshot_id") or parent
            if merged_snap != parent:
                publish_snapshot(repository, scratch, target, parent, merged_snap, user.username)
        except HTTPException:
            raise
        except (RuntimeError, OSError, ValueError) as exc:
            raise HTTPException(422, str(exc)) from exc
        finally:
            shutil.rmtree(location, ignore_errors=True)
            if not location.exists():
                release_workspace(repository, scratch_path)

    updated = store.update_pr(
        number,
        state="merged",
        head_snapshot=source,
        base_snapshot=parent,
        merged_at=datetime.now(UTC).isoformat(),
        merged_by=user.username,
        merge_snapshot_id=merged_snap,
    )
    schedule_repo_webhooks(
        repository.root,
        repo,
        "pr.merged",
        {
            "summary": f"PR #{number} merged into {target} by {user.username}: {pr['title']}",
            "fields": {
                "PR": f"#{number}",
                "Target": target,
                "Snapshot": merged_snap[:12],
                "Merged by": user.username,
            },
        },
        loop=request.app.state.jobs._loop,
    )
    return {
        "status": "merged",
        "snapshot_id": merged_snap,
        "pull": _enrich_pr(request, repository, store, updated or pr, include_threads=True),
    }





router.include_router(settings_router)
