"""Self-contained, print-ready HTML/PDF Formula Student Design Event & Engineering Evidence Pack
(`talos report --fsae-design --html`, PLAN.md §2.4 & §4 Phase 4).
"""

from __future__ import annotations

import html
from typing import Any

from talos_ci.report.analysis import build_enriched_diff
from talos_ci.vcs import TalosRepository


def _esc(val: Any) -> str:
    return html.escape(str(val))


def _svg_lap_delta_bars(circuits: list[dict[str, Any]]) -> str:
    if not circuits:
        return ""
    valid = [c for c in circuits if c.get("delta_lap_time_s") is not None]
    if not valid:
        return ""
    max_abs = max(max(abs(float(c["delta_lap_time_s"])) for c in valid), 0.05)
    row_h = 30
    w = 640
    h = len(valid) * row_h + 24
    mid_x = 380
    bar_max = 190

    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="100%" style="max-width:{w}px;display:block;margin:8px 0 4px">',
        f'<line x1="{mid_x}" y1="8" x2="{mid_x}" y2="{h - 10}" stroke="#9ca3af" stroke-width="1"/>',
    ]
    for i, c in enumerate(valid):
        y = 14 + i * row_h
        dt = float(c["delta_lap_time_s"])
        bw = (abs(dt) / max_abs) * bar_max
        bx = mid_x - bw if dt < 0 else mid_x
        color = "#15803d" if dt <= 0 else "#b91c1c"
        parts.append(
            f'<text x="12" y="{y + 13}" font-family="SF Mono, Roboto Mono, monospace" font-size="12" fill="#111827">{_esc(c["circuit"])}</text>'
        )
        parts.append(
            f'<rect x="{bx:.1f}" y="{y + 2}" width="{max(bw, 2.0):.1f}" height="15" rx="2" fill="{color}"/>'
        )
        label_x = (bx - 8) if dt < 0 else (bx + bw + 8)
        anchor = "end" if dt < 0 else "start"
        parts.append(
            f'<text x="{label_x:.1f}" y="{y + 13}" text-anchor="{anchor}" '
            f'font-family="SF Mono, Roboto Mono, monospace" font-size="11.5" font-weight="600" fill="{color}">'
            f'{dt:+.3f} s</text>'
        )
    parts.append("</svg>")
    return "".join(parts)


def _svg_gps_track_map(circuit_name: str, trace: list[dict[str, float]]) -> str:
    if len(trace) < 4:
        return ""
    xs = [p["x_m"] for p in trace]
    ys = [p["y_m"] for p in trace]
    min_x, max_x = min(xs), max(xs)
    min_y, max_y = min(ys), max(ys)
    span_x = max(max_x - min_x, 1.0)
    span_y = max(max_y - min_y, 1.0)
    w, h, pad = 320, 210, 18
    scale = min((w - 2 * pad) / span_x, (h - 2 * pad) / span_y)
    ox = pad + (w - 2 * pad - span_x * scale) * 0.5
    oy = pad + (h - 2 * pad - span_y * scale) * 0.5

    def mx(x: float) -> float:
        return ox + (x - min_x) * scale

    def my(y: float) -> float:
        return h - (oy + (y - min_y) * scale)

    segs = []
    for i in range(len(trace) - 1):
        p0, p1 = trace[i], trace[i + 1]
        seg_dt = p1["delta_time_s"] - p0["delta_time_s"]
        col = "#15803d" if seg_dt < -0.0004 else ("#b91c1c" if seg_dt > 0.0004 else "#6b7280")
        segs.append(
            f'<line x1="{mx(p0["x_m"]):.1f}" y1="{my(p0["y_m"]):.1f}" '
            f'x2="{mx(p1["x_m"]):.1f}" y2="{my(p1["y_m"]):.1f}" '
            f'stroke="{col}" stroke-width="2.6" stroke-linecap="round"/>'
        )
    return (
        f'<div style="border:1px solid #d1d5db;border-radius:6px;padding:10px;background:#fff">'
        f'<div style="font-size:11.5px;font-weight:600;color:#374151;margin-bottom:4px">'
        f'2D GPS Track Map · {_esc(circuit_name)} '
        f'<span style="font-weight:400;color:#6b7280">(green = faster, red = slower)</span></div>'
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="100%" style="max-width:{w}px;display:block">'
        + "".join(segs)
        + f'<circle cx="{mx(trace[0]["x_m"]):.1f}" cy="{my(trace[0]["y_m"]):.1f}" r="4" fill="#111827"/>'
        + "</svg></div>"
    )


def generate_fsae_design_html(
    repo: TalosRepository,
    base_ref: str,
    head_ref: str,
) -> str:
    """Render a standalone printable HTML/PDF Formula Student Design Event evidence pack."""
    diff = build_enriched_diff(
        repo,
        base_ref,
        head_ref,
        include_heatmap=False,
        include_traces=True,
        max_trace_points=180,
    )
    audit_verify = repo.audit_verify()

    base_snap = diff["base_snapshot"]
    head_snap = diff["head_snapshot"]
    gs = diff["gate_summary"]
    geom_head = (diff.get("geometry_check") or {}).get("head") or {}
    reg_profile = geom_head.get("regulation_profile", "fsae-2026")
    violations = geom_head.get("violations", [])
    fc = diff["aero_delta"]["full_car"]
    wlt = diff.get("weighted_lap_time_s") or {}

    mesh_diffs = [(f["path"], f["mesh_diff"]) for f in diff["files"] if f.get("mesh_diff")]
    param_rows = []
    for f in diff["files"]:
        for pd in f.get("param_diffs") or []:
            param_rows.append((f["path"], pd))

    first_circuit = diff["circuits"][0]["circuit"] if diff["circuits"] else None
    first_trace = diff["traces"].get(first_circuit, []) if first_circuit else []

    def fmt(v: float | None, d: int = 3, signed: bool = False) -> str:
        if v is None:
            return "—"
        return f"{v:{'+' if signed else ''}.{d}f}"

    gates_html = "".join(
        f"<tr><td><code>{_esc(g['name'])}</code></td><td>{_esc(g['stage'])}</td>"
        f"<td><span class='badge badge-{_esc(g['status'])}'>{_esc(g['status'].upper())}</span></td>"
        f"<td><code>{_esc(g['expression'])}</code></td><td>{_esc(g['detail'])}</td></tr>"
        for g in diff["gates"]
    )

    def fmt_pct_suffix(val: float | None) -> str:
        return f" ({val:+.1f}%)" if val is not None else ""

    params_html = "".join(
        f"<tr><td><code>{_esc(fp)}</code></td><td><code>{_esc(pd['key_path'])}</code></td>"
        f"<td class='num'>{_esc(pd.get('old_value', '—'))}</td>"
        f"<td class='num'>{_esc(pd.get('new_value', '—'))}</td>"
        f"<td class='num'><strong>{fmt(pd.get('numeric_delta'), 4, True)}"
        f"{fmt_pct_suffix(pd.get('pct_delta'))}</strong></td></tr>"
        for fp, pd in param_rows
    )

    circuits_html = "".join(
        f"<tr><td><strong>{_esc(c['circuit'])}</strong></td>"
        f"<td class='num'>{fmt(c.get('base_lap_time_s'), 3)}</td>"
        f"<td class='num'>{fmt(c.get('head_lap_time_s'), 3)}</td>"
        f"<td class='num' style='color:{'#15803d' if (c.get('delta_lap_time_s') or 0) <= 0 else '#b91c1c'};font-weight:600'>"
        f"{fmt(c.get('delta_lap_time_s'), 3, True)}</td>"
        f"<td class='num'>{' / '.join(f'{s:+.3f}' for s in c.get('delta_sectors_s', [])) or '—'}</td>"
        f"<td class='num'>{fmt(c.get('head_top_speed_kmh'), 1)} ({fmt(c.get('delta_top_speed_kmh'), 1, True)})</td></tr>"
        for c in diff["circuits"]
    )

    derivs_html = "".join(
        f"<tr><td><code>{_esc(item['derivation']['stage'])}</code></td>"
        f"<td><code>{_esc(item['derivation']['solver']['name'])} {_esc(item['derivation']['solver']['version'])}</code></td>"
        f"<td><code>{_esc(item['id'][:16])}</code></td>"
        f"<td><code>{_esc(item['derivation']['derivation_key'][:16])}</code></td>"
        f"<td class='num'>{item['derivation'].get('compute', {}).get('wall_seconds', 0.0) * 1000.0:.1f} ms</td>"
        f"<td class='num'>{item['derivation'].get('compute', {}).get('atr_units', 0.0):.4f} AU</td></tr>"
        for item in diff["derivations"].get("head", [])
    )

    mesh_section = ""
    for mpath, md in mesh_diffs:
        mesh_section += (
            f"<p><strong>Artifact:</strong> <code>{_esc(mpath)}</code> ({_esc(md['encoding_b'])}) · "
            f"<strong>Watertight:</strong> {'Yes' if md['watertight_b'] else 'NO'} · "
            f"<strong>Triangles:</strong> {md['triangle_count_a']:,} → {md['triangle_count_b']:,} · "
            f"<strong>Max Hausdorff Δ:</strong> {md['max_dev_mm']:.3f} mm (p95 {md['p95_dev_mm']:.3f} mm) · "
            f"<strong>Cell reuse:</strong> {md['cell_reuse_ratio'] * 100.0:.1f}%</p>"
        )

    chain_badge = (
        f"<span class='badge badge-pass'>CHAIN VERIFIED ({audit_verify['total_events']} events · head {audit_verify['head_hash'][:12]})</span>"
        if audit_verify["valid"]
        else f"<span class='badge badge-fail'>CHAIN CORRUPTED at seq {audit_verify['first_corrupt_seq']}</span>"
    )

    return f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>TalosCI Formula Student Design Event Evidence Pack — {_esc(base_ref)} → {_esc(head_ref)}</title>
<style>
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0; padding: 28px 36px; color: #111827; background: #ffffff;
    font-family: "Helvetica Neue", Helvetica, "Roboto", "Segoe UI", Arial, sans-serif;
    font-size: 13px; line-height: 1.5; max-width: 980px; margin-inline: auto;
  }}
  h1 {{ font-size: 22px; margin: 0 0 6px; letter-spacing: -0.02em; }}
  h2 {{ font-size: 15px; margin: 24px 0 8px; padding-bottom: 5px; border-bottom: 1px solid #d1d5db; }}
  .sub {{ color: #4b5563; margin-bottom: 14px; font-size: 12.5px; }}
  code {{ font-family: "SF Mono", "Roboto Mono", ui-monospace, Menlo, monospace; font-size: 11.5px; background: #f3f4f6; padding: 1px 4px; border-radius: 3px; }}
  .kpi-strip {{ display: grid; grid-template-columns: repeat(4, 1fr); gap: 10px; margin: 14px 0 18px; }}
  .kpi {{ border: 1px solid #d1d5db; border-radius: 6px; padding: 10px 12px; background: #f9fafb; }}
  .kpi-lbl {{ font-size: 11px; color: #6b7280; }}
  .kpi-val {{ font-family: "SF Mono", "Roboto Mono", monospace; font-size: 18px; font-weight: 700; margin-top: 2px; }}
  .kpi-sub {{ font-family: "SF Mono", "Roboto Mono", monospace; font-size: 11px; color: #374151; }}
  table {{ width: 100%; border-collapse: collapse; margin: 8px 0 14px; font-size: 12px; }}
  th, td {{ padding: 7px 10px; border-bottom: 1px solid #e5e7eb; text-align: left; }}
  th {{ background: #f9fafb; color: #4b5563; font-weight: 600; }}
  .num {{ text-align: right; font-family: "SF Mono", "Roboto Mono", monospace; font-variant-numeric: tabular-nums; }}
  .badge {{ display: inline-block; padding: 2px 7px; border-radius: 4px; font-size: 11px; font-weight: 600; }}
  .badge-pass {{ background: #dcfce7; color: #166534; }}
  .badge-warn {{ background: #fef9c3; color: #854d0e; }}
  .badge-fail {{ background: #fee2e2; color: #991b1b; }}
  .visual-grid {{ display: grid; grid-template-columns: 1.4fr 1fr; gap: 14px; align-items: start; margin-top: 10px; }}
  .footer {{ margin-top: 28px; padding-top: 10px; border-top: 1px solid #d1d5db; font-size: 11px; color: #6b7280; display: flex; justify-content: space-between; }}
  @media print {{ body {{ padding: 0; max-width: none; }} .no-print {{ display: none; }} }}
</style>
</head>
<body>
  <div style="display:flex;justify-content:space-between;align-items:flex-start;gap:12px">
    <div>
      <h1>Formula Student / Motorsport Design Justification Pack</h1>
      <div class="sub">
        <strong>Comparison:</strong> <code>{_esc(base_ref)}</code> ({_esc(base_snap['id'][:12])}) →
        <code>{_esc(head_ref)}</code> ({_esc(head_snap['id'][:12])}) ·
        <strong>Regulations:</strong> <code>{_esc(reg_profile)}</code>
      </div>
    </div>
    <button class="no-print" onclick="window.print()" style="padding:6px 12px;border:1px solid #111827;background:#111827;color:#fff;border-radius:5px;cursor:pointer;font-weight:600">
      Print / Save PDF
    </button>
  </div>

  <div style="display:flex;gap:10px;flex-wrap:wrap;align-items:center;margin-bottom:8px">
    <span class="badge {'badge-pass' if gs.get('failed', 0) == 0 else 'badge-fail'}">
      GATES: {gs.get('passed', 0)} PASS · {gs.get('warned', 0)} WARN · {gs.get('failed', 0)} FAIL
    </span>
    <span class="badge {'badge-pass' if not violations else 'badge-fail'}">
      LEGALITY BOX ({_esc(reg_profile)}): {'0 VIOLATIONS' if not violations else f'{len(violations)} VIOLATIONS'}
    </span>
    {chain_badge}
  </div>

  <div class="kpi-strip">
    <div class="kpi">
      <div class="kpi-lbl">Weighted Suite Lap</div>
      <div class="kpi-val">{fmt(wlt.get('head'), 3)} s</div>
      <div class="kpi-sub">Δ {fmt(wlt.get('delta'), 4, True)} s</div>
    </div>
    <div class="kpi">
      <div class="kpi-lbl">Full-Car CL (Downforce)</div>
      <div class="kpi-val">{fmt((fc.get('cl') or {}).get('head'), 3)}</div>
      <div class="kpi-sub">Δ {fmt((fc.get('cl') or {}).get('delta'), 3, True)}</div>
    </div>
    <div class="kpi">
      <div class="kpi-lbl">Full-Car L/D Efficiency</div>
      <div class="kpi-val">{fmt((fc.get('l_over_d') or {}).get('head'), 3)}</div>
      <div class="kpi-sub">Δ {fmt((fc.get('l_over_d') or {}).get('delta'), 3, True)}</div>
    </div>
    <div class="kpi">
      <div class="kpi-lbl">Front Aero Balance</div>
      <div class="kpi-val">{fmt((fc.get('front_balance_pct') or {}).get('head'), 2)}%</div>
      <div class="kpi-sub">Δ {fmt((fc.get('front_balance_pct') or {}).get('delta'), 2, True)}%</div>
    </div>
  </div>

  <h2>1. Geometry &amp; Rulebook Compliance</h2>
  {mesh_section or '<p>No STL surface deltas between snapshots.</p>'}

  <h2>2. Parameter Modifications</h2>
  {'<table><thead><tr><th>File</th><th>Parameter</th><th class="num">Base</th><th class="num">Head</th><th class="num">Delta</th></tr></thead><tbody>' + params_html + '</tbody></table>' if params_html else '<p>No YAML/JSON parameter modifications.</p>'}

  <h2>3. Multi-Circuit Dynamic Performance &amp; Sector Deltas</h2>
  <table>
    <thead><tr><th>Circuit</th><th class="num">Base (s)</th><th class="num">Head (s)</th><th class="num">Δ Lap (s)</th><th class="num">Δ S1 / S2 / S3</th><th class="num">Top Speed (km/h)</th></tr></thead>
    <tbody>{circuits_html}</tbody>
  </table>
  <div class="visual-grid">
    <div>{_svg_lap_delta_bars(diff['circuits'])}</div>
    <div>{_svg_gps_track_map(first_circuit, first_trace) if first_circuit else ''}</div>
  </div>

  <h2>4. Declarative Regression Gates</h2>
  <table>
    <thead><tr><th>Gate</th><th>Stage</th><th>Status</th><th>Assertion</th><th>Detail</th></tr></thead>
    <tbody>{gates_html}</tbody>
  </table>

  <h2>5. Cryptographic Provenance &amp; Reproducibility Hashes (Head)</h2>
  <table>
    <thead><tr><th>Stage</th><th>Solver</th><th>Derivation ID</th><th>Derivation Key</th><th class="num">Wall</th><th class="num">ATR</th></tr></thead>
    <tbody>{derivs_html}</tbody>
  </table>

  <div class="footer">
    <span>Generated by TalosCI · Apache 2.0 Engineering VCS &amp; Simulation CI/CD</span>
    <span>Head Snapshot: {_esc(head_snap['id'])}</span>
  </div>
</body>
</html>
"""
