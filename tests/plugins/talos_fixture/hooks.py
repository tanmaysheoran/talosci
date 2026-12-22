from talos_ci.report.analysis import _derivs_by_stage, _metric_delta


def enrich_diff(repo, base_ref, head_ref, *, include_traces, max_trace_points):
    base, head = (
        _derivs_by_stage(repo.snapshot_derivations(ref))
        .get("score", {})
        .get("derivation", {})
        .get("metrics", {})
        for ref in (base_ref, head_ref)
    )
    return {
        "panel_score": _metric_delta(base, head, "score"),
        "panel_options": {"traces": include_traces, "points": max_trace_points},
    }


def brief(repo, base_ref, head_ref, *, format):
    return f"# Fixture brief ({format}): {base_ref} to {head_ref}\n"


def stage_params(worker_name, project, params):
    if worker_name != "fixture.mesh":
        return {}, {}
    profile = {"_panel_profile": project.regulation_profile}
    if project.regulations is None:
        return profile, {}
    limit = {"_limit_mm": project.regulations.min_ground_clearance_mm}
    return {**profile, **limit}, limit
