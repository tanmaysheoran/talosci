"""Self-contained bundle for the GitHub Pages workbench."""

import json
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

from talos_ci.report.analysis import build_audit_summary, build_dag_view, build_enriched_diff
from talos_ci.report.builder import generate_review_report, report_formats
from talos_ci.server.repos import pipeline_summary
from talos_ci.vcs import TalosRepository


def export_static_demo_json(
    repo: TalosRepository,
    base_ref: str,
    head_ref: str,
    out_path: str | Path,
    *,
    max_preview_triangles: int = 30_000,
) -> Path:
    """Export stored comparison data and decoded preview meshes."""
    diff = build_enriched_diff(
        repo, base_ref, head_ref, include_heatmap=True, include_traces=True, max_trace_points=220
    )
    branches = repo.branches()
    meshes: dict[str, dict[str, Any]] = {}
    for path in diff.get("mesh_paths", []):
        for label, ref in (("base", base_ref), ("head", head_ref)):
            try:
                preview = repo.mesh_preview_at_rev(ref, path, max_triangles=max_preview_triangles)
            except RuntimeError:
                continue
            preview["positions"] = [round(value, 3) for value in preview["positions"]]
            preview["normals"] = [round(value, 4) for value in preview["normals"]]
            meshes.setdefault(path, {})[label] = preview

    bundle = {
        "mode": "static_demo",
        "generated_at": datetime.now(UTC).isoformat().replace("+00:00", "Z"),
        "default_base": base_ref,
        "default_head": head_ref,
        "status": {
            "repo_root": str(repo.root),
            "status": repo.status(),
            "branches": branches,
            "pipeline": pipeline_summary(repo),
        },
        "snapshots": {"branch": head_ref, "branches": branches, "snapshots": repo.log(head_ref, 30)},
        "diff": diff,
        "meshes": meshes,
        "dag": build_dag_view(repo, head_ref),
        "audit": build_audit_summary(repo, limit=100),
        "report_markdown": generate_review_report(repo, base_ref, head_ref, format="markdown"),
    }
    if "fsae_design" in report_formats():
        bundle["report_fsae_design"] = generate_review_report(
            repo, base_ref, head_ref, format="fsae_design"
        )
    dest = Path(out_path)
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_text(json.dumps(bundle, separators=(",", ":")))
    return dest
