"""Branch update rules shared by repository API callers and MCP."""

DEFAULT_PROTECTED_BRANCHES = frozenset({"main", "master"})


def check_branch_update(
    branch: str | None,
    *,
    actor_type: str = "human",
    repo_admin: bool = True,
    protected: frozenset[str] = DEFAULT_PROTECTED_BRANCHES,
) -> None:
    if branch is None or branch.removeprefix("refs/heads/") not in protected:
        return
    if actor_type == "agent":
        raise ValueError(
            f"Branch protection: AI agents cannot commit directly to protected branch '{branch}'. "
            "Create an isolated branch or call `talos_propose_sweep`."
        )
    if not repo_admin:
        raise ValueError(f"Branch protection: project admin access is required to update '{branch}'.")
