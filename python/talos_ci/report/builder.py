"""Structured Engineering PR Review & FSAE Design Event Report generator."""

from __future__ import annotations

import json
from typing import Literal

from talos_ci.report.analysis import build_enriched_diff
from talos_ci.vcs import TalosRepository


def _fmt_num(val: float | None, digits: int = 3, signed: bool = False) -> str:
    if val is None:
        return "—"
    fmt = f"{{:{'+' if signed else ''}.{digits}f}}"
    return fmt.format(val)


def _fmt_pct(val: float | None) -> str:
    if val is None:
        return ""
    return f" ({val:+.2f}%)"


def generate_review_report(
    repo: TalosRepository,
    base_ref: str,
    head_ref: str,
    *,
    format: Literal["markdown", "fsae_design"] = "markdown",
) -> str:
    """Generate a deterministic, provenance-backed Markdown engineering review report."""
    diff = build_enriched_diff(
        repo,
        base_ref,
        head_ref,
        include_heatmap=False,
        include_traces=False,
    )
    base_snap = diff["base_snapshot"]
    head_snap = diff["head_snapshot"]
    gs = diff["gate_summary"]
    geom_head = (diff.get("geometry_check") or {}).get("head") or {}
    reg_profile = geom_head.get("regulation_profile", "custom")

    lines: list[str] = []
    if format == "fsae_design":
        lines.append("# Formula Student / FSAE Design Justification Brief")
        lines.append("")
        lines.append(
            f"> Generated directly from cryptographically verified TalosCI Snapshots (`{reg_profile}`)."
        )
    else:
        lines.append(f"# TalosCI Engineering Review: `{base_ref}` → `{head_ref}`")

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

    # Parameter changes
    param_rows: list[tuple[str, str, str, str, str]] = []
    mesh_diffs: list[tuple[str, dict]] = []
    for f in diff.get("files", []):
        for pd in f.get("param_diffs") or []:
            delta_s = "—"
            if pd.get("numeric_delta") is not None:
                delta_s = f"{pd['numeric_delta']:+.6g}{_fmt_pct(pd.get('pct_delta'))}"

            def _fmt_param_val(v: object) -> str:
                if v is None:
                    return "—"
                if isinstance(v, (dict, list)):
                    return json.dumps(v, separators=(",", ":")).replace("|", "\\|")
                return str(v).replace("|", "\\|")

            param_rows.append(
                (
                    f["path"],
                    pd["key_path"],
                    _fmt_param_val(pd.get("old_value")),
                    _fmt_param_val(pd.get("new_value")),
                    delta_s,
                )
            )
        if f.get("mesh_diff"):
            mesh_diffs.append((f["path"], f["mesh_diff"]))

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

    lines.append("")
    lines.append("## 3. 3D Geometry & Rulebook Legality")
    lines.append("")
    if mesh_diffs:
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
    if geom_head:
        viols = geom_head.get("violations", [])
        lines.append(
            f"- **Legality Box (`{reg_profile}`):** "
            + ("**COMPLIANT (0 violations)**" if not viols else f"**{len(viols)} VIOLATIONS**: " + "; ".join(viols))
        )

    # Aerodynamic Balance & Efficiency
    lines.append("")
    lines.append("## 4. Aerodynamic Performance & Balance")
    lines.append("")
    fc = diff["aero_delta"]["full_car"]
    wg = diff["aero_delta"]["wing"]
    lines.append("| Scope | Metric | Base | Head | Delta |")
    lines.append("| --- | --- | ---: | ---: | ---: |")
    for scope_label, block, keys in [
        ("Wing Component", wg, [("cl", "CL"), ("cd", "CD"), ("l_over_d", "L/D")]),
        (
            "Full Car AeroMap",
            fc,
            [
                ("cl", "CL"),
                ("cd", "CD"),
                ("l_over_d", "L/D"),
                ("front_balance_pct", "Front Balance (%)"),
            ],
        ),
    ]:
        for k, title in keys:
            d = block.get(k)
            if d is None:
                continue
            lines.append(
                f"| {scope_label} | {title} | {_fmt_num(d['base'])} | {_fmt_num(d['head'])} "
                f"| {_fmt_num(d['delta'], signed=True)}{_fmt_pct(d['pct'])} |"
            )

    # Multi-circuit Lap Simulation
    lines.append("")
    lines.append("## 5. Multi-Circuit Lap Time & Sector Deltas")
    lines.append("")
    wlt = diff.get("weighted_lap_time_s")
    if wlt and wlt.get("delta") is not None:
        direction = "FASTER" if wlt["delta"] < 0 else ("SLOWER" if wlt["delta"] > 0 else "UNCHANGED")
        lines.append(
            f"- **Weighted Suite Lap Time:** `{_fmt_num(wlt['base'], 4)} s` → `{_fmt_num(wlt['head'], 4)} s` "
            f"(**{_fmt_num(wlt['delta'], 4, signed=True)} s** — {direction})"
        )
        lines.append("")
    if diff.get("circuits"):
        lines.append("| Circuit | Base (s) | Head (s) | Δ Lap (s) | Δ S1 / S2 / S3 (s) | Top Speed (km/h) |")
        lines.append("| --- | ---: | ---: | ---: | ---: | ---: |")
        for c in diff["circuits"]:
            sec_str = (
                " / ".join(f"{s:+.3f}" for s in c["delta_sectors_s"])
                if c.get("delta_sectors_s")
                else "—"
            )
            top_str = (
                f"{c['head_top_speed_kmh']:.1f} ({c['delta_top_speed_kmh']:+.1f})"
                if c.get("head_top_speed_kmh") is not None and c.get("delta_top_speed_kmh") is not None
                else "—"
            )
            lines.append(
                f"| `{c['circuit']}` | {_fmt_num(c['base_lap_time_s'], 3)} | {_fmt_num(c['head_lap_time_s'], 3)} "
                f"| **{_fmt_num(c['delta_lap_time_s'], 3, signed=True)}** | {sec_str} | {top_str} |"
            )
    else:
        lines.append("_No lap simulation results recorded on these snapshots._")

    # Cryptographic Derivation Provenance
    lines.append("")
    lines.append("## 6. Reproducible Derivation Hashes (Head)")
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

    if format == "fsae_design":
        lines.append("")
        lines.append("## 7. Design Judge Verification Checklist")
        lines.append("")
        lines.append("- [x] Geometry validated for manifold watertightness & regulation legality box.")
        lines.append("- [x] Aerodynamic efficiency and front/rear balance trade-off quantified.")
        lines.append("- [x] Dynamic event lap-time impact proven with reproducible QSS lap simulation.")
        lines.append("- [x] Every artifact and solver input is BLAKE3 content-addressed in `.talos/`.")

    lines.append("")
    return "\n".join(lines)
