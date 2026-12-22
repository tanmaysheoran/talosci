"""Generic engineering review report and dispatch to report formats added by plugins."""

from __future__ import annotations

import json
from typing import Any

from talos_ci._optional import MissingExtraError, install_hint
from talos_ci.plugins import plugin_reports
from talos_ci.report.analysis import _derivs_by_stage, _metric_delta, build_enriched_diff
from talos_ci.vcs import TalosRepository

_COMPONENT_REPORTS = {"fsae_design": "aero", "fsae_design_html": "aero"}


def _fmt_num(val: float | None, digits: int = 3, signed: bool = False) -> str:
    if val is None:
        return "—"
    fmt = f"{{:{'+' if signed else ''}.{digits}f}}"
    return fmt.format(val)


def _fmt_pct(val: float | None) -> str:
    if val is None:
        return ""
    return f" ({val:+.2f}%)"


def report_formats() -> list[str]:
    """List the Markdown report formats available from the host and installed plugins."""
    return sorted({"markdown", *(name for name in plugin_reports() if not name.endswith("_html"))})


def report_generator(name: str) -> Any:
    """Load a plugin report, or explain which component provides it."""
    if load := plugin_reports().get(name):
        return load()
    if component := _COMPONENT_REPORTS.get(name):
        raise MissingExtraError(
            f"The '{name}' report needs the '{component}' component.\n" + install_hint(component)
        )
    raise ValueError(f"Unknown report format '{name}'. Available formats: {report_formats()}")


def generate_review_report(
    repo: TalosRepository,
    base_ref: str,
    head_ref: str,
    *,
    format: str = "markdown",
) -> str:
    """Generate a deterministic, provenance-backed Markdown engineering review report."""
    if format == "markdown" and "markdown" not in plugin_reports():
        return _generic_report(repo, base_ref, head_ref)
    return report_generator(format)(repo, base_ref, head_ref, format=format)


def _fmt_param_val(v: object) -> str:
    if v is None:
        return "—"
    text = json.dumps(v, separators=(",", ":")) if isinstance(v, (dict, list)) else str(v)
    return text.replace("|", "\\|")


def _generic_report(repo: TalosRepository, base_ref: str, head_ref: str) -> str:
    diff = build_enriched_diff(
        repo, base_ref, head_ref, include_heatmap=False, include_traces=False
    )
    lines = [f"# TalosCI Engineering Review: `{base_ref}` → `{head_ref}`"]
    for section in (
        _provenance_section,
        _parameter_section,
        _geometry_section,
        _metric_section,
        _derivation_section,
    ):
        section(lines, diff)
    lines.append("")
    return "\n".join(lines)


def _provenance_section(lines: list[str], diff: dict[str, Any]) -> None:
    base_ref, head_ref = diff["base_rev"], diff["head_rev"]
    base_snap = diff["base_snapshot"]
    head_snap = diff["head_snapshot"]
    gs = diff["gate_summary"]
    lines.append("")
    lines.append("## 1. Snapshot Provenance & Gate Scorecard")
    lines.append("")
    lines.append(
        f"- **Base:** `{base_ref}` (`{base_snap['id'][:12]}`) — "
        f"{base_snap['snapshot']['message']} _(by {base_snap['snapshot']['author']}, {base_snap['snapshot']['actor_type']})_"
    )
    lines.append(
        f"- **Head:** `{head_ref}` (`{head_snap['id'][:12]}`) — "
        f"{head_snap['snapshot']['message']} _(by {head_snap['snapshot']['author']}, {head_snap['snapshot']['actor_type']})_"
    )
    verdict = "PASS" if gs.get("failed", 0) == 0 else "FAIL"
    lines.append(
        f"- **Gate Verdict:** **{verdict}** "
        f"(`{gs.get('passed', 0)}` passed, `{gs.get('warned', 0)}` warned, `{gs.get('failed', 0)}` failed)"
    )

    if diff.get("gates"):
        lines.append("")
        lines.append("| Gate | Stage | Severity | Status | Assertion | Detail |")
        lines.append("| --- | --- | --- | --- | --- | --- |")
        for g in diff["gates"]:
            lines.append(
                f"| `{g['name']}` | `{g['stage']}` | {g['severity']} | **{g['status'].upper()}** "
                f"| `{g['expression']}` | {g['detail']} |"
            )


def _parameter_section(lines: list[str], diff: dict[str, Any]) -> None:
    param_rows: list[tuple[str, str, str, str, str]] = []
    for f in diff["files"]:
        for pd in f.get("param_diffs") or []:
            delta_s = "—"
            if pd.get("numeric_delta") is not None:
                delta_s = f"{pd['numeric_delta']:+.6g}{_fmt_pct(pd.get('pct_delta'))}"

            param_rows.append(
                (
                    f["path"],
                    pd["key_path"],
                    _fmt_param_val(pd.get("old_value")),
                    _fmt_param_val(pd.get("new_value")),
                    delta_s,
                )
            )

    lines.append("")
    lines.append("## 2. Parameter Changes")
    lines.append("")
    if param_rows:
        lines.append("| File | Parameter | Base | Head | Delta |")
        lines.append("| --- | --- | ---: | ---: | ---: |")
        for fp, kp, ov, nv, ds in param_rows:
            lines.append(f"| `{fp}` | `{kp}` | `{ov}` | `{nv}` | **{ds}** |")
    else:
        lines.append("_No YAML/JSON parameter modifications detected._")


def _geometry_section(lines: list[str], diff: dict[str, Any]) -> None:
    lines.append("")
    lines.append("## 3. Geometry Changes")
    lines.append("")
    mesh_diffs = [(f["path"], f["mesh_diff"]) for f in diff["files"] if f.get("mesh_diff")]
    if not mesh_diffs:
        lines.append("_No mesh modifications detected._")
    for path, md in mesh_diffs:
        lines.append(f"### `{path}` (`{md['encoding_b']}`)")
        lines.append("")
        if md["geometry_identical"]:
            lines.append("- **Geometry identical** (presentation/re-export delta only).")
        else:
            lines.append(
                f"- **Surface Deviation (Hausdorff):** max **{md['max_dev_mm']:.3f} mm** | "
                f"p95 `{md['p95_dev_mm']:.3f} mm` | mean `{md['mean_dev_mm']:.3f} mm`"
            )
            lines.append(
                f"- **Mesh Topology & Spatial Reuse:** `{md['triangle_count_a']:,}` → `{md['triangle_count_b']:,}` tris | "
                f"reused `{md['cells_reused']}/{md['cells_total_b']}` cells "
                f"(`{md['cell_reuse_ratio'] * 100.0:.1f}%` unchanged `mesh-cells-v1` geometry)"
            )
            lines.append(
                f"- **Frontal Area:** `{md['frontal_area_a_m2']:.4f}` → `{md['frontal_area_b_m2']:.4f} m²`"
                f"{_fmt_pct(md.get('frontal_area_delta_pct'))} | "
                f"**Watertight:** `{md['watertight_a']}` → `{md['watertight_b']}`"
            )
            bd = md["bbox_delta_mm"]
            lines.append(
                f"- **Bounding Box Delta (mm):** `dx={bd[0]:+.2f}`, `dy={bd[1]:+.2f}`, `dz={bd[2]:+.2f}`"
            )


def _metric_section(lines: list[str], diff: dict[str, Any]) -> None:
    base = _derivs_by_stage(diff["derivations"]["base"])
    head = _derivs_by_stage(diff["derivations"]["head"])
    lines.append("")
    lines.append("## 4. Stage Metrics")
    lines.append("")
    rows = []
    for stage in dict.fromkeys([*head, *base]):
        before, after = (
            side.get(stage, {}).get("derivation", {}).get("metrics", {}) for side in (base, head)
        )
        for key in dict.fromkeys([*after, *before]):
            d = _metric_delta(before, after, key)
            if d is not None and (d["base"] is not None or d["head"] is not None):
                rows.append(
                    f"| `{stage}` | `{key}` | {_fmt_num(d['base'])} | {_fmt_num(d['head'])} "
                    f"| {_fmt_num(d['delta'], signed=True)}{_fmt_pct(d['pct'])} |"
                )
    if rows:
        lines.append("| Stage | Metric | Base | Head | Delta |")
        lines.append("| --- | --- | ---: | ---: | ---: |")
        lines.extend(rows)
    else:
        lines.append("_No numeric stage metrics recorded on these snapshots._")


def _derivation_section(lines: list[str], diff: dict[str, Any]) -> None:
    lines.append("")
    lines.append("## 5. Reproducible Derivation Hashes (Head)")
    lines.append("")
    head_derivs = diff["derivations"].get("head", [])
    if head_derivs:
        lines.append("| Stage | Solver | Derivation ID | Derivation Key | Wall (ms) | ATR Units |")
        lines.append("| --- | --- | --- | --- | ---: | ---: |")
        for item in head_derivs:
            d = item["derivation"]
            comp = d.get("compute", {})
            lines.append(
                f"| `{d['stage']}` | `{d['solver']['name']} {d['solver']['version']}` "
                f"| `{item['id'][:12]}` | `{d['derivation_key'][:12]}` "
                f"| {comp.get('wall_seconds', 0.0) * 1000.0:.1f} | {comp.get('atr_units', 0.0):.4f} |"
            )
    else:
        lines.append("_No derivations attached to head snapshot._")
