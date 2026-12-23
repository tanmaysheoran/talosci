"""Human-readable rendering and workflow helpers for pending OpenFOAM mesh merges."""

from __future__ import annotations

import sys
import tempfile
from importlib import import_module
from pathlib import Path
from typing import Any

import typer

from talos_ci import TalosRepository

from .application import _emit_json, console, err_console


def _outcome_label(outcome: str) -> str:
    return {
        "possible_auto_merge": "Possible auto-merge",
        "conflict": "Mesh merge conflict",
        "regeneration_required": "Regeneration required",
        "blocked": "Mesh merge blocked",
        "auto_merged": "Auto-merged",
    }.get(outcome, outcome)


def render_mesh_merge(repo: TalosRepository, mesh_merge: dict[str, Any]) -> None:
    """Render grouped OpenFOAM mesh review summaries, regions, and next valid commands."""
    src = mesh_merge.get("source_ref") or (mesh_merge.get("theirs") or "")[:12]
    tgt = mesh_merge.get("target_ref") or (mesh_merge.get("ours") or "")[:12]
    console.print(
        f"\n[bold]Pending mesh {mesh_merge['kind']}[/bold] "
        f"(phase: [cyan]{mesh_merge['phase']}[/cyan], generation {mesh_merge['generation']})"
    )
    for group in mesh_merge.get("groups", []):
        label = _outcome_label(group["outcome"])
        style = "yellow" if group["outcome"] == "possible_auto_merge" else "red"
        console.print(f"\n[bold {style}]{label}[/bold {style}] • [bold]{group['path']}[/bold]")
        console.print(f"  Source: {src}    Target: {tgt}")
        cid = group.get("candidate_id")
        did = group.get("draft_id")
        if cid:
            approved = " (approved)" if group.get("approved") else ""
            console.print(f"  Candidate: [cyan]{cid}[/cyan]{approved}")
        elif did:
            console.print(f"  Draft: [dim]{did}[/dim]")
        reasons = ", ".join(group.get("reason_codes", [])) or "none"
        console.print(
            f"  Origin: {group['origin']}    Identity: {group['identity']}    Reasons: {reasons}"
        )
        counts = group.get("counts") or {}
        ours_n = counts.get("ours_only", 0)
        theirs_n = counts.get("theirs_only", 0)
        ident_n = counts.get("identical", 0)
        div_n = counts.get("divergent", 0)
        if ours_n or theirs_n or ident_n or div_n:
            console.print(
                f"  Points changed: ours {ours_n:,}; theirs {theirs_n:,}; "
                f"identical {ident_n:,}; divergent {div_n:,}; regions: {group.get('region_count', 0)}"
            )
        val = group.get("validation") or {}
        if val.get("mandatory"):
            console.print(f"  Validation: mandatory={val['mandatory']}")
        if group.get("stale_inputs"):
            console.print(f"  Stale inputs: {', '.join(group['stale_inputs'])}")
        if group.get("region_count", 0) > 0:
            page = repo.mesh_merge_regions(group["path"], cursor=0, limit=12)
            for idx, reg in enumerate(page.get("regions", []), start=1):
                causes = ", ".join(reg.get("causes", []))
                console.print(
                    f"  Region {idx} ({reg['region_id']}): "
                    f"{reg['severity']} {causes}", markup=False
                )
        if "check_mesh_required" in group.get("reason_codes", []):
            console.print("  A trusted checkMesh result is required. This build cannot certify synthesized meshes.")
        if "coupled_mesh" in group.get("reason_codes", []):
            console.print("  Resolve dependent time or partition meshes together in a new revision.")
        console.print("  Mesh results stay private until approval and completion.")
        _print_next_commands(group)


def _print_next_commands(group: dict[str, Any]) -> None:
    path = group["path"]
    cid = group.get("candidate_id")
    actions = set(group.get("next_actions", []))
    console.print("  Review: talos merge --preview")
    if "accept_auto" in actions and cid and not group.get("approved"):
        console.print(f"  Accept: talos merge --accept-auto --candidate {cid}")
    if "resolve_region" in actions:
        console.print(f"  Resolve region: talos resolve {path} --region <id> --ours|--theirs|--base")
    if "whole_mesh" in actions:
        console.print(f"  Whole side: talos resolve {path} --ours|--theirs --whole-mesh")
    if "export_inputs" in actions:
        console.print(f"  Export inputs: talos merge --export-inputs <empty-dir> --group {path}")
    if "from_dir" in actions:
        console.print(f"  Import mesh: talos resolve {path} --from-dir <mesh-dir>")
    console.print("  Cancel: talos merge --abort")


def select_group(pending: dict[str, Any], group: str | None) -> dict[str, Any]:
    """Select one pending mesh group, requiring --group when multiple groups exist."""
    groups = pending.get("groups", [])
    if not groups:
        err_console.print("[red]error:[/red] no pending mesh groups exist")
        raise typer.Exit(1)
    if group is not None:
        for item in groups:
            if item["path"] == group:
                return item
        err_console.print(f"[red]error:[/red] unknown pending mesh group '{group}'")
        raise typer.Exit(2)
    if len(groups) > 1:
        err_console.print("[red]error:[/red] multiple mesh groups are pending; specify --group")
        raise typer.Exit(2)
    return groups[0]


def run_accept_auto(
    repo: TalosRepository,
    candidate: str | None,
    *,
    as_json: bool,
) -> None:
    """Validate and execute `talos merge --accept-auto [--candidate ID]`."""
    pending = repo.pending_mesh_merge()
    if pending is None:
        err_console.print("[red]error:[/red] no pending mesh merge to accept")
        raise typer.Exit(1)
    acceptable = [
        g
        for g in pending.get("groups", [])
        if g.get("candidate_id") and not g.get("approved") and g["outcome"] == "possible_auto_merge"
    ]
    chosen_id = candidate
    if chosen_id is None:
        if len(acceptable) != 1:
            err_console.print(
                "[red]error:[/red] specify --candidate <full-candidate-id> to accept"
            )
            raise typer.Exit(2)
        if as_json or not sys.stdin.isatty():
            err_console.print(
                "[red]error:[/red] non-interactive --accept-auto requires --candidate <id>"
            )
            raise typer.Exit(2)
        target = acceptable[0]
        chosen_id = target["candidate_id"]
        console.print(
            f"Candidate [cyan]{chosen_id}[/cyan] for [bold]{target['path']}[/bold] "
            f"(origin={target['origin']}, identity={target['identity']})"
        )
        if not typer.confirm("Approve and apply this validated mesh candidate?"):
            raise typer.Exit(1)
    rep = repo.accept_auto_mesh_merge(chosen_id, expected_generation=pending["generation"])
    if as_json:
        _emit_json(rep)
        return
    if rep.get("pending"):
        console.print(
            "[yellow]Approved candidate; remaining blockers must be resolved before finishing.[/yellow]"
        )
        if rep.get("mesh_merge"):
            render_mesh_merge(repo, rep["mesh_merge"])
        raise typer.Exit(1)
    snap = rep["snapshot_id"][:12] if rep.get("snapshot_id") else ""
    console.print(f"Merge status: [bold green]{rep['status']}[/bold green] {snap}")


def run_regenerate(
    repo: TalosRepository,
    group: str | None,
    recipe: str | None,
    *,
    as_json: bool,
) -> None:
    """Dispatch optional OpenFOAM mesh-only regeneration or print offline export guidance."""
    pending = repo.pending_mesh_merge()
    if pending is None:
        err_console.print("[red]error:[/red] no pending mesh merge to regenerate")
        raise typer.Exit(1)
    selected = select_group(pending, group)
    group_key = selected["path"]
    expected_recipe = selected.get("recipe_profile")
    chosen_recipe = recipe or expected_recipe or "default"
    if expected_recipe and recipe and recipe != expected_recipe:
        err_console.print(
            f"[red]error:[/red] recipe '{recipe}' does not match expected profile '{expected_recipe}'"
        )
        raise typer.Exit(2)
    try:
        plugin = import_module("talos_openfoam.mesh_regen")
    except ModuleNotFoundError:
        payload = {
            "status": "plugin_unavailable",
            "group": group_key,
            "recipe": chosen_recipe,
            "generation": pending["generation"],
            "guidance": (
                f"Optional OpenFOAM plugin is not installed. Run "
                f"`talos merge --export-inputs <empty-dir> --group {group_key}`, "
                f"regenerate offline, then run "
                f"`talos resolve {group_key} --from-dir <mesh-dir>`."
            ),
        }
        if as_json:
            _emit_json(payload)
            return
        console.print(f"[yellow]{payload['guidance']}[/yellow]")
        raise typer.Exit(1) from None
    with tempfile.TemporaryDirectory(prefix="talos-regen-") as tmp_root:
        export_dir = Path(tmp_root) / "inputs"
        exported = repo.export_mesh_inputs(group_key, export_dir)
        result = plugin.regenerate_polymesh(
            export_dir=export_dir,
            group_key=group_key,
            recipe=chosen_recipe,
            manifest_path=Path(exported["manifest_path"]),
        )
        updated = repo.adopt_mesh_result(
            group_key,
            from_dir=Path(result["mesh_dir"]),
            expected_generation=pending["generation"],
        )
        payload = {
            "status": "regenerated",
            "group": group_key,
            "recipe": chosen_recipe,
            "check_mesh": result.get("check_mesh"),
            "mesh_merge": updated,
        }
        if as_json:
            _emit_json(payload)
            return
        console.print(f"Regenerated and validated [bold]{group_key}[/bold].")
        render_mesh_merge(repo, updated)


def run_mesh_resolve(
    repo: TalosRepository,
    path: str,
    *,
    ours: bool,
    theirs: bool,
    base: bool,
    manual: bool,
    region: str | None,
    whole_mesh: bool,
    from_dir: Path | None,
    as_json: bool,
) -> bool:
    """Handle mesh-specific resolve flags; return True if handled, False for legacy file resolve."""
    side_count = sum((ours, theirs, base))
    if region is not None and whole_mesh:
        err_console.print("[red]error:[/red] cannot combine --region with --whole-mesh")
        raise typer.Exit(2)
    if from_dir is not None:
        if side_count > 0 or manual or region is not None or whole_mesh:
            err_console.print(
                "[red]error:[/red] --from-dir cannot be combined with side, --region, --whole-mesh, or --manual"
            )
            raise typer.Exit(2)
        updated = repo.adopt_mesh_result(path, from_dir=from_dir)
        if as_json:
            _emit_json({"resolved": path, "mode": "from_dir", "mesh_merge": updated})
            return True
        console.print(f"Adopted validated mesh directory for [bold]{path}[/bold].")
        render_mesh_merge(repo, updated)
        return True
    if region is not None or whole_mesh:
        if side_count != 1 or manual:
            flag = "--region" if region is not None else "--whole-mesh"
            err_console.print(
                f"[red]error:[/red] {flag} requires exactly one of --ours, --theirs, or --base"
            )
            raise typer.Exit(2)
        side = "ours" if ours else "theirs" if theirs else "base"
        if region is not None:
            updated = repo.resolve_mesh_region(path, region, side)
            if as_json:
                _emit_json({"resolved": path, "region": region, "side": side, "mesh_merge": updated})
                return True
            console.print(
                f"Resolved region [cyan]{region}[/cyan] in [bold]{path}[/bold] keeping [cyan]{side}[/cyan]"
            )
        else:
            updated = repo.resolve_mesh_whole_group(path, side)
            if as_json:
                _emit_json({"resolved": path, "whole_mesh": True, "side": side, "mesh_merge": updated})
                return True
            console.print(f"Selected whole mesh side [cyan]{side}[/cyan] for [bold]{path}[/bold]")
        render_mesh_merge(repo, updated)
        return True
    if base:
        err_console.print("[red]error:[/red] --base requires --region or --whole-mesh")
        raise typer.Exit(2)
    if manual and not (ours or theirs):
        pending = repo.pending_mesh_merge()
        clean = path.rstrip("/")
        if pending and any(g["path"] == clean for g in pending.get("groups", [])):
            updated = repo.adopt_mesh_result(clean)
            if as_json:
                _emit_json({"resolved": path, "mode": "manual", "mesh_merge": updated})
                return True
            console.print(f"Adopted validated in-place mesh at [bold]{path}[/bold]")
            render_mesh_merge(repo, updated)
            return True
    return False
