from __future__ import annotations

import json
from pathlib import Path

import typer

from talos_ci import (
    canonicalize_stl,
    run_mesh_bench,
)

from .application import (
    _GPU_HELP,
    _emit_json,
    _mesh_repo,
    _open_repo,
    console,
    mesh_app,
)


@mesh_app.command("inspect")
def mesh_inspect(
    target: str = typer.Argument(..., help="Workspace path or content hash."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Inspect storage encoding, cell count, stream sizes, predictor, and fallback reason."""
    repo = _open_repo()
    rep = repo.mesh_inspect(target)
    if as_json:
        _emit_json(rep)
        return
    console.print(f"Content Hash: [bold]{rep['content_hash']}[/bold]")
    console.print(f"Encoding:     [cyan]{rep['encoding']}[/cyan]  ({rep['size_bytes']} B raw)")
    if rep["fallback_reason"]:
        console.print(f"Fallback:     [yellow]{rep['fallback_reason']}[/yellow]")
    if rep["encoding"] == "mesh-cells-v1":
        console.print(f"Geom Hash:    {rep['geom_hash']}")
        console.print(
            f"Geometry:     {rep['triangle_count']} tris | {rep['cell_count']} cells | "
            f"predictor={rep['normal_predictor']}"
        )
        console.print(
            f"Streams:      HEAD={rep['head_bytes']} B | GEOM={rep['geom_bytes']} B | "
            f"AUX={rep['aux_bytes']} B ({rep['aux_mode']}) | "
            f"ORD={rep['ord_bytes']} B ({rep['ord_mode']})"
        )
        if rep["bytes_per_triangle"] is not None:
            console.print(f"Uncomp B/tri: {rep['bytes_per_triangle']:.2f}")
    elif rep["encoding"] == "polymesh-delta-v1":
        console.print(
            f"Patch stream: {rep['total_codec_bytes']} B before CAS framing (base excluded)"
        )
    elif rep["encoding"] == "adaptive-streams-v1":
        console.print(f"Streams:      {rep['total_codec_bytes']} B before CAS framing")
    elif rep["encoding"] == "ugrid-v1":
        grid = rep["ugrid"]
        console.print(f"UGRID:        {grid['byte_order']}-endian {grid['precision']}")
        console.print(
            f"Surface:      {grid['points']} points | {grid['triangles']} triangles | "
            f"{grid['quads']} quads"
        )
        console.print(
            f"Volume:       {grid['tetrahedra']} tetrahedra | {grid['pyramids']} pyramids | "
            f"{grid['prisms']} prisms | {grid['hexahedra']} hexahedra"
        )


@mesh_app.command("canonicalize")
def mesh_canonicalize(
    in_stl: Path = typer.Argument(..., help="Input binary STL file."),
    out_stl: Path = typer.Argument(..., help="Output canonical binary STL file."),
) -> None:
    """Rewrite a binary STL in canonical order, rotation, predictor-1 normals, and zero attrs."""
    res = canonicalize_stl(in_stl, out_stl)
    console.print(
        f"Canonicalized {res['input_path']} -> [bold]{res['output_path']}[/bold] "
        f"({res['output_bytes']} B, hash={res['content_hash'][:12]})"
    )


@mesh_app.command("verify")
def mesh_verify(
    ctx: typer.Context,
    target: str = typer.Argument(..., help="Workspace path or content hash."),
    gpu: bool | None = typer.Option(None, "--gpu/--no-gpu", help=_GPU_HELP),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Decode a stored mesh layout and verify exact content_hash match."""
    repo = _mesh_repo(ctx, gpu)
    rep = repo.mesh_verify(target)
    if as_json:
        _emit_json(rep)
        return
    status_str = "[bold green]OK[/bold green]" if rep["ok"] else "[bold red]FAIL[/bold red]"
    console.print(
        f"Verify {rep['content_hash'][:12]} ({rep['encoding']}, {rep['size_bytes']} B): {status_str}"
    )


@mesh_app.command("preview")
def mesh_preview(
    target: str = typer.Argument(..., help="Workspace path or content hash."),
    max_triangles: int = typer.Option(
        50_000, "--max-triangles", help="Target triangle budget for UI preview."
    ),
    out: Path | None = typer.Option(None, "--out", help="Optional output JSON path for Three.js."),
) -> None:
    """Decode a reduced-resolution STL or UGRID boundary preview."""
    repo = _open_repo()
    rep = repo.mesh_preview(target, max_triangles=max_triangles)
    if out:
        out.write_text(json.dumps(rep))
        console.print(f"Wrote preview mesh to [bold]{out}[/bold]")
    console.print(
        f"Preview decoded: {rep['original_triangle_count']} -> "
        f"[bold cyan]{rep['preview_triangle_count']}[/bold cyan] tris "
        f"({rep['vertex_count']} verts, decimated={rep['decimated']})"
    )


@mesh_app.command("bench")
def mesh_bench(
    in_stl: Path | None = typer.Argument(None, help="Optional binary STL file to benchmark."),
    as_json: bool = typer.Option(False, "--json", help="Emit JSON output."),
) -> None:
    """Benchmark mesh-cells-v1 vs raw-cdc storage, throughput, and edit reuse."""
    rep = run_mesh_bench(in_stl)
    if as_json:
        _emit_json(rep)
        return
    console.print(
        f"Mesh Bench ({rep['triangle_count']} tris, {rep['raw_bytes'] / 1_048_576:.2f} MiB raw):"
    )
    console.print(
        f"  mesh-cells-v1 + Zstd: [bold green]{rep['mesh_disk_bytes_per_tri']:.2f} B/tri[/bold green] "
        f"({rep['mesh_disk_bytes'] / 1_048_576:.2f} MiB, {rep['compression_ratio_vs_raw_file']:.2f}x)"
    )
    console.print(
        f"  raw-cdc + Zstd:       {rep['raw_cdc_disk_bytes_per_tri']:.2f} B/tri "
        f"({rep['raw_cdc_disk_bytes'] / 1_048_576:.2f} MiB) | "
        f"savings: [bold]{rep['savings_vs_raw_cdc_pct']:+.1f}%[/bold]"
    )
    console.print(
        f"  Throughput:           encode={rep['encode_mesh_mb_s']:.1f} MB/s | "
        f"decode={rep['decode_mesh_mb_s']:.1f} MB/s | raw-cdc={rep['encode_raw_cdc_mb_s']:.1f} MB/s"
    )
    if rep["flap_edit_cell_reuse_ratio"] is not None:
        console.print(f"  Flap edit cell reuse: {rep['flap_edit_cell_reuse_ratio'] * 100.0:.1f}%")


