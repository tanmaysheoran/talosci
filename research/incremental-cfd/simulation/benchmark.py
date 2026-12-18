"""Cold vs mapped-warm restart benchmark on a 2D midspan section of the rear wing (OpenFOAM v2406).

Run from research/incremental-cfd/:

    python simulation/benchmark.py --out build/section

Pipeline (serial, one core, every OpenFOAM step in its own `docker run` of opencfd/openfoam-default:2406):

  1. geometry   rear_profile(delta) for delta = 0 and each --deltas value; contract checks.
  2. mesh       gmsh (host) -> ASCII MSH 2.2 -> gmshToFoam -> patch types -> checkMesh, once per angle.
  3. baseline   delta 0: potentialFoam + simpleFoam (cold).
  4. per delta  cold: potentialFoam + simpleFoam
                warm: mapFields ../baseline -sourceTime latestTime (mapFieldsDict with empty patchMap and
                      cuttingPatches: internal field only) + simpleFoam (no potentialFoam)
                Both use a byte-identical copy of that angle's polyMesh and identical controls.

Results: <out>/results.json (summary), <out>/histories/<case>.json (per-iteration data),
logs under <out>/meshes/*/logs and <out>/cases/*/logs. Exit status 0 = all runs completed and
converged by the rule; 2 = completed but some run did not converge; 1 = a stage failed.
"""

from __future__ import annotations

import argparse
import dataclasses
import datetime as dt
import hashlib
import json
import math
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import time
import traceback
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]  # research/incremental-cfd
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from simulation import foamcase, mesh2d

SCHEMA = "talosci.incremental-cfd.section2d-benchmark/v1"
DEFAULT_IMAGE = "opencfd/openfoam-default:2406"
TOOLS = ("gmshToFoam", "checkMesh", "potentialFoam", "mapFields", "simpleFoam")
POLYMESH_FILES = (
    "points",
    "faces",
    "owner",
    "neighbour",
    "boundary",
    "cellZones",
    "faceZones",
    "pointZones",
)

# Same environment convention as python/talos_ci/workers/docker_runner.py (`bash -lc`), with a fallback
# that sources the OpenFOAM bashrc if the login shell did not, and a hard failure if tools are missing.
OPENFOAM_ENV = (
    "if ! command -v simpleFoam >/dev/null 2>&1; then "
    "for f in /usr/lib/openfoam/openfoam2406/etc/bashrc /openfoam/bash.rc; do "
    'if [ -f "$f" ]; then . "$f"; break; fi; done; fi; '
    "if ! command -v simpleFoam >/dev/null 2>&1; then "
    'echo "benchmark: OpenFOAM environment not found in container" >&2; exit 97; fi; '
)


class StageError(RuntimeError):
    pass


def utc_now() -> str:
    return dt.datetime.now(dt.UTC).isoformat(timespec="seconds")


def tag(delta: float) -> str:
    return "d" + f"{delta:.2f}".replace("-", "m").replace(".", "p")


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


# --------------------------------------------------------------------------- docker


@dataclasses.dataclass
class Docker:
    image: str
    root: Path
    cpus: float
    cpuset: str | None
    memory_gb: int
    timeout_s: int

    def argv(self, workdir: Path, command: str, name: str) -> list[str]:
        rel = workdir.resolve().relative_to(self.root)
        argv = [
            "docker", "run", "--rm", "--init", "--name", name,
            "--label", "talos.research=incremental-cfd-section2d",
            "--network", "none", "--cap-drop", "ALL", "--security-opt", "no-new-privileges",
            "--pids-limit", "512", "--user", f"{os.getuid()}:{os.getgid()}", "-e", "HOME=/tmp",
            f"--cpus={self.cpus:g}", f"--memory={self.memory_gb}g",
        ]  # fmt: skip
        if self.cpuset:
            argv.append(f"--cpuset-cpus={self.cpuset}")
        argv += ["-v", f"{self.root}:/work", "-w", f"/work/{rel.as_posix()}", self.image]
        # The image's login profile can reset PWD even with docker -w.
        return argv + [
            "bash",
            "-lc",
            OPENFOAM_ENV + 'cd "$1" || exit 98; ' + command,
            "benchmark",
            f"/work/{rel.as_posix()}",
        ]

    def run(self, workdir: Path, command: str, log: Path, step: str) -> dict:
        name = f"w12cfd-{step}-{uuid.uuid4().hex[:8]}"
        argv = self.argv(workdir, command, name)
        log.parent.mkdir(parents=True, exist_ok=True)
        print(f"  [{step}] {command}  ({log.relative_to(self.root)})", flush=True)
        started = utc_now()
        timed_out = False
        t0 = time.perf_counter()
        with log.open("w") as fh:
            proc = subprocess.Popen(argv, stdout=fh, stderr=subprocess.STDOUT)
            try:
                rc = proc.wait(timeout=self.timeout_s)
            except subprocess.TimeoutExpired:
                timed_out = True
                subprocess.run(
                    ["docker", "kill", name], capture_output=True, timeout=60, check=False
                )
                rc = proc.wait()
            except KeyboardInterrupt:
                subprocess.run(
                    ["docker", "kill", name], capture_output=True, timeout=60, check=False
                )
                proc.wait()
                raise
        wall = time.perf_counter() - t0
        print(f"  [{step}] rc={rc} wall={wall:.2f}s", flush=True)
        return {
            "command": command,
            "docker_argv": argv,
            "container": name,
            "log": log.relative_to(self.root).as_posix(),
            "started_utc": started,
            "wall_s": wall,
            "rc": rc,
            "timed_out": timed_out,
        }


def check_stage(rec: dict, root: Path, *, need_end: bool = True) -> str:
    """Raise StageError unless the containerised step finished cleanly; return the log text."""
    text = (root / rec["log"]).read_text(errors="replace")
    tail = "\n".join(text.splitlines()[-30:])
    if rec["timed_out"]:
        raise StageError(f"{rec['command']!r} timed out after {rec['wall_s']:.0f}s\n{tail}")
    if rec["rc"] != 0:
        raise StageError(f"{rec['command']!r} exited with rc={rec['rc']}\n{tail}")
    if "FOAM FATAL" in text:
        raise StageError(f"{rec['command']!r} reported FOAM FATAL ERROR\n{tail}")
    if need_end and not re.search(r"^End\s*$", text, re.MULTILINE):
        raise StageError(f"{rec['command']!r} did not print 'End'\n{tail}")
    return text


def docker_preflight(dock: Docker, out: Path) -> dict:
    if shutil.which("docker") is None:
        raise StageError("docker binary not found in PATH")
    r = subprocess.run(
        ["docker", "image", "inspect", "--format", "{{.Id}}", dock.image],
        capture_output=True,
        text=True,
        check=False,
    )
    if r.returncode != 0:
        raise StageError(
            f"image {dock.image} not available locally (pull it first): {r.stderr.strip()}"
        )
    image_id = r.stdout.strip()
    pre = out / "preflight"
    pre.mkdir(parents=True, exist_ok=True)
    rec = dock.run(
        pre,
        'echo "WM_PROJECT_VERSION=$WM_PROJECT_VERSION"; command -v ' + " ".join(TOOLS),
        pre / "env.log",
        "preflight",
    )
    text = check_stage(rec, out, need_end=False)
    m = re.search(r"WM_PROJECT_VERSION=(\S*)", text)
    version = m.group(1) if m else ""
    if not version:
        raise StageError("WM_PROJECT_VERSION is empty inside the container")
    noop = [dock.run(pre, "true", pre / f"noop{i}.log", "noop")["wall_s"] for i in range(3)]
    return {
        "image": dock.image,
        "image_id": image_id,
        "openfoam_version": version,
        "tools": [ln.strip() for ln in text.splitlines() if ln.strip().startswith("/")],
        "noop_container_wall_s": noop,
        "noop_container_wall_median_s": statistics.median(noop),
    }


# --------------------------------------------------------------------------- results


class Results:
    def __init__(self, out: Path, data: dict):
        self.out = out
        self.data = data

    def save(self) -> None:
        tmp = self.out / "results.json.tmp"
        tmp.write_text(
            json.dumps(_clean(self.data), indent=2, allow_nan=False, default=_json_default) + "\n"
        )
        tmp.replace(self.out / "results.json")


def _json_default(o):
    if isinstance(o, Path):
        return o.as_posix()
    raise TypeError(f"not JSON serialisable: {type(o).__name__}")


def _clean(v):
    """JSON cannot hold NaN/inf; keep them visible as strings rather than dropping them."""
    if isinstance(v, float) and not math.isfinite(v):
        return str(v)
    if isinstance(v, dict):
        return {k: _clean(x) for k, x in v.items()}
    if isinstance(v, list):
        return [_clean(x) for x in v]
    return v


# --------------------------------------------------------------------------- convergence


@dataclasses.dataclass(frozen=True)
class Rule:
    window: int = 100  # iterations
    residual: float = 1e-4  # every solved field's initial residual at the candidate iteration
    coef_rel: float = (
        1e-3  # peak-to-peak of Cl and Cd over the window <= coef_rel * max(|value|, coef_floor)
    )
    coef_floor: float = 0.01

    def describe(self) -> str:
        return (
            f"first iteration n >= {self.window} where every initial residual at n is <= {self.residual:g} and, "
            f"over iterations n-{self.window - 1}..n, max-min of total Cl and of total Cd is <= "
            f"{self.coef_rel:g} * max(|value at n|, {self.coef_floor:g}). Causal: uses no data after n."
        )


def find_convergence(iters: list[dict], total: dict, rule: Rule) -> dict:
    row = {round(t): i for i, t in enumerate(total["Time"])}
    cl, cd = total["Cl"], total["Cd"]
    fields = sorted({"p", "Ux", "Uy", "k", "omega"} | {f for it in iters for f in it["initial"]})
    for it in iters:
        n = it["iteration"]
        if n < rule.window or n not in row:
            continue
        if any(not (it["initial"].get(f, math.inf) <= rule.residual) for f in fields):
            continue
        idx = [row.get(m) for m in range(n - rule.window + 1, n + 1)]
        if None in idx:
            continue
        ok = True
        for series in (cl, cd):
            vals = [series[j] for j in idx]
            if not (
                max(vals) - min(vals) <= rule.coef_rel * max(abs(series[row[n]]), rule.coef_floor)
            ):
                ok = False
                break
        if ok:
            return {
                "converged": True,
                "iteration": n,
                "solver_execution_s": it["execution_s"],
                "Cl": cl[row[n]],
                "Cd": cd[row[n]],
                "residuals": it["initial"],
            }
    return {
        "converged": False,
        "iteration": None,
        "solver_execution_s": None,
        "fields_checked": fields,
    }


# --------------------------------------------------------------------------- stages


def make_mesh(
    tagname: str, delta: float, polys: dict, ref: mesh2d.Reference, args, ctx: dict
) -> dict:
    out: Path = ctx["out"]
    mdir = out / "meshes" / tagname
    rec: dict = {
        "delta_deg": delta,
        "dir": mdir.relative_to(out).as_posix(),
        "status": "running",
        "stages": {},
    }
    print(f"[mesh {tagname}] gmsh", flush=True)
    t0 = time.perf_counter()
    rec["gmsh"] = mesh2d.build_mesh(polys, ref, ctx["mesh_settings"], mdir / "mesh.msh")
    rec["stages"]["gmsh"] = {"wall_s": time.perf_counter() - t0}
    cells = rec["gmsh"]["cells"]
    print(
        f"[mesh {tagname}] {cells} cells, gmsh {rec['stages']['gmsh']['wall_s']:.1f}s", flush=True
    )
    if not (args.min_cells <= cells <= args.max_cells):
        raise StageError(
            f"gmsh produced {cells} cells, outside --min-cells/--max-cells [{args.min_cells}, {args.max_cells}]"
        )
    if args.mesh_only:
        rec["status"] = "ok"
        return rec
    dock: Docker = ctx["docker"]
    foamcase.write_system(mdir, ctx["force_ref"], ctx["controls"])
    st = dock.run(
        mdir, "gmshToFoam mesh.msh", mdir / "logs" / "gmshToFoam.log", f"{tagname}-gmshToFoam"
    )
    rec["stages"]["gmshToFoam"] = st
    check_stage(st, out)
    t0 = time.perf_counter()
    rec["patch_faces"] = foamcase.set_patch_types(mdir / "constant" / "polyMesh" / "boundary")
    rec["stages"]["patch_types"] = {"wall_s": time.perf_counter() - t0}
    st = dock.run(mdir, "checkMesh", mdir / "logs" / "checkMesh.log", f"{tagname}-checkMesh")
    rec["stages"]["checkMesh"] = st
    text = check_stage(st, out)
    rec["checkMesh"] = cm = foamcase.parse_checkmesh(text)
    if not cm["mesh_ok"] or cm["failed_checks"]:
        raise StageError(f"checkMesh failed {cm['failed_checks']} checks (see {st['log']})")
    if cm["cells"] != cells:
        raise StageError(f"checkMesh reports {cm['cells']} cells, gmsh wrote {cells}")
    poly = mdir / "constant" / "polyMesh"
    rec["polyMesh_sha256"] = _polymesh_digest(poly)
    rec["status"] = "ok"
    return rec


def _polymesh_digest(poly: Path) -> str:
    h = hashlib.sha256()
    for name in POLYMESH_FILES:
        p = poly / name
        if p.is_file():
            h.update(name.encode() + b"\0" + p.read_bytes())
    return h.hexdigest()


def run_case(name: str, kind: str, delta: float, mesh: dict, args, ctx: dict) -> dict:
    out: Path = ctx["out"]
    dock: Docker = ctx["docker"]
    case = out / "cases" / name
    rec: dict = {
        "kind": kind,
        "delta_deg": delta,
        "mesh": mesh["dir"],
        "dir": case.relative_to(out).as_posix(),
        "status": "running",
        "stages": {},
    }
    ctx["results"].data["cases"][name] = rec
    print(f"[case {name}] {kind}", flush=True)

    t0 = time.perf_counter()
    foamcase.write_case(case, ctx["flow"], ctx["force_ref"], ctx["controls"])
    src = out / mesh["dir"] / "constant" / "polyMesh"
    dst = case / "constant" / "polyMesh"
    dst.mkdir(parents=True)
    for fname in POLYMESH_FILES:
        if (src / fname).is_file():
            shutil.copy2(src / fname, dst / fname)
    rec["polyMesh_sha256"] = _polymesh_digest(dst)
    if rec["polyMesh_sha256"] != mesh["polyMesh_sha256"]:
        raise StageError("copied polyMesh digest differs from the generated mesh")
    rec["stages"]["setup"] = {"wall_s": time.perf_counter() - t0}

    logs = case / "logs"
    if kind == "warm":
        source = ctx["results"].data["cases"][ctx["baseline"]]
        (case / "system/mapFieldsDict").write_text(
            "FoamFile { version 2.0; format ascii; class dictionary; object mapFieldsDict; }\n"
            "patchMap ();\ncuttingPatches ();\n"
        )
        cmd = f"mapFields ../{ctx['baseline']} -sourceTime latestTime -mapMethod {args.map_method}"
        rec["init"] = {
            "method": "mapFields",
            "source_case": ctx["baseline"],
            "source_time": source["final"]["iteration"],
        }
        st = dock.run(case, cmd, logs / "mapFields.log", f"{name}-mapFields")
        rec["stages"]["mapFields"] = st
    else:
        rec["init"] = {"method": "potentialFoam"}
        st = dock.run(case, "potentialFoam", logs / "potentialFoam.log", f"{name}-potentialFoam")
        rec["stages"]["potentialFoam"] = st
    check_stage(st, out)

    st = dock.run(case, "simpleFoam", logs / "simpleFoam.log", f"{name}-simpleFoam")
    rec["stages"]["simpleFoam"] = st
    log_text = (out / st["log"]).read_text(errors="replace")
    solver = foamcase.parse_solver_log(log_text)
    iters = solver.pop("iterations")
    # Keep whatever history exists even if the solver failed, then judge the stage.
    coeffs, coeff_error = None, None
    try:
        coeffs = foamcase.read_force_coeffs(case)
    except (OSError, RuntimeError, ValueError) as exc:
        coeff_error = exc
    _write_history(out, name, iters, coeffs)
    rec["history"] = f"histories/{name}.json"
    check_stage(st, out)
    if coeff_error is not None:
        raise StageError(f"force coefficients unreadable: {coeff_error}")
    if not iters:
        raise StageError("simpleFoam log contains no completed iterations")
    if solver["fatal"] or solver["incomplete_last_iteration"]:
        raise StageError("simpleFoam log shows a fatal error or an incomplete final iteration")

    last = iters[-1]
    total = coeffs["total"]
    final: dict = {"iteration": last["iteration"], "initial_residuals": last["initial"]}
    for obj, cols in coeffs.items():
        rows = [i for i, t in enumerate(cols["Time"]) if round(t) == last["iteration"]]
        if not rows:
            raise StageError(f"coeffs_{obj} has no row for final iteration {last['iteration']}")
        vals = {k: cols[k][rows[-1]] for k in ("Cd", "Cl", "CmPitch") if k in cols}
        if not foamcase.is_finite(*vals.values()) or not {"Cd", "Cl"} <= set(vals):
            raise StageError(f"coeffs_{obj} final values missing or non-finite: {vals}")
        final[obj] = vals
    final["yPlus"] = foamcase.read_yplus(case)
    rec["final"] = final
    rec["solver"] = {
        **solver,
        "iterations_run": last["iteration"],
        "stopped_by": "residualControl"
        if solver["residual_control_converged_at"]
        else "maxIterations",
        "execution_s": last["execution_s"],
        "clock_s": last["clock_s"],
        "first_iteration_execution_s": iters[0]["execution_s"],
    }
    rec["convergence"] = find_convergence(iters, total, ctx["rule"])
    init_wall = rec["stages"]["mapFields" if kind == "warm" else "potentialFoam"]["wall_s"]
    conv = rec["convergence"]
    rec["timing_s"] = {
        "setup_python": rec["stages"]["setup"]["wall_s"],
        "init_container_wall": init_wall,
        "simpleFoam_container_wall": st["wall_s"],
        "simpleFoam_execution_total": last["execution_s"],
        "simpleFoam_execution_to_converged": conv["solver_execution_s"],
        "init_wall_plus_execution_to_converged": (init_wall + conv["solver_execution_s"])
        if conv["converged"]
        else None,
    }
    rec["status"] = "ok"
    c = final["total"]
    print(
        f"[case {name}] {last['iteration']} its ({rec['solver']['stopped_by']}), Cl={c['Cl']:.5f} Cd={c['Cd']:.5f}, "
        f"converged={'@' + str(conv['iteration']) if conv['converged'] else 'NO'}",
        flush=True,
    )
    return rec


def _write_history(out: Path, name: str, iters: list[dict], coeffs: dict | None) -> None:
    fields = sorted({f for it in iters for f in it["initial"]})
    hist = {
        "case": name,
        "iteration": [it["iteration"] for it in iters],
        "execution_s": [it["execution_s"] for it in iters],
        "clock_s": [it["clock_s"] for it in iters],
        "initial_residual": {f: [it["initial"].get(f) for it in iters] for f in fields},
        "final_residual": {f: [it["final"].get(f) for it in iters] for f in fields},
        "linear_iterations": {f: [it["linear_iterations"].get(f) for it in iters] for f in fields},
        "force_coefficients": coeffs,
    }
    path = out / "histories" / f"{name}.json"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(_clean(hist), allow_nan=False) + "\n")


def _ratio(a, b):
    return a / b if isinstance(a, (int, float)) and isinstance(b, (int, float)) and b > 0 else None


def compare(delta: float, cold: dict, warm: dict, baseline: dict) -> dict:
    cc, wc = cold["convergence"], warm["convergence"]
    valid = bool(cc["converged"] and wc["converged"] and baseline["convergence"]["converged"])
    cf, wf = cold["final"]["total"], warm["final"]["total"]
    res = {
        "delta_deg": delta,
        "cold_case": cold["name"],
        "warm_case": warm["name"],
        "same_polyMesh": cold["polyMesh_sha256"] == warm["polyMesh_sha256"],
        "baseline_converged": baseline["convergence"]["converged"],
        "both_converged": bool(cc["converged"] and wc["converged"]),
        "valid": valid,
        "iterations_to_converge": {
            "cold": cc["iteration"],
            "warm": wc["iteration"],
            "cold_over_warm": _ratio(cc["iteration"], wc["iteration"]),
        },
        "solver_execution_s_to_converge": {
            "cold": cc["solver_execution_s"],
            "warm": wc["solver_execution_s"],
            "cold_over_warm": _ratio(cc["solver_execution_s"], wc["solver_execution_s"]),
        },
        "init_container_wall_s": {
            "cold_potentialFoam": cold["timing_s"]["init_container_wall"],
            "warm_mapFields": warm["timing_s"]["init_container_wall"],
        },
        "init_wall_plus_execution_to_converge_s": {
            "cold": cold["timing_s"]["init_wall_plus_execution_to_converged"],
            "warm": warm["timing_s"]["init_wall_plus_execution_to_converged"],
            "cold_over_warm": _ratio(
                cold["timing_s"]["init_wall_plus_execution_to_converged"],
                warm["timing_s"]["init_wall_plus_execution_to_converged"],
            ),
        },
        "iterations_run": {
            "cold": cold["solver"]["iterations_run"],
            "warm": warm["solver"]["iterations_run"],
        },
        "container_wall_s_as_run": {
            "cold": cold["timing_s"]["init_container_wall"]
            + cold["timing_s"]["simpleFoam_container_wall"],
            "warm": warm["timing_s"]["init_container_wall"]
            + warm["timing_s"]["simpleFoam_container_wall"],
        },
        "final_total": {
            "cold": cf,
            "warm": wf,
            "warm_minus_cold": {k: wf[k] - cf[k] for k in cf if k in wf},
        },
    }
    if cc["converged"] and wc["converged"]:
        res["converged_total"] = {
            "cold": {"Cl": cc["Cl"], "Cd": cc["Cd"]},
            "warm": {"Cl": wc["Cl"], "Cd": wc["Cd"]},
            "warm_minus_cold": {"Cl": wc["Cl"] - cc["Cl"], "Cd": wc["Cd"] - cc["Cd"]},
        }
    return res


# --------------------------------------------------------------------------- main


def parse_args(argv=None) -> argparse.Namespace:
    p = argparse.ArgumentParser(
        description=__doc__.split("\n\n")[0],
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog="See simulation/README.md for the method, outputs and exit codes.",
    )
    p.add_argument(
        "--out",
        type=Path,
        required=True,
        help="new or empty scratch directory (bind-mounted at /work)",
    )
    p.add_argument(
        "--deltas",
        default="0.5,2",
        help="comma-separated flap deltas in degrees (baseline 0 is implicit)",
    )
    p.add_argument(
        "--mesh-only", action="store_true", help="geometry checks and gmsh meshes only; no Docker"
    )
    p.add_argument("--image", default=DEFAULT_IMAGE)
    p.add_argument(
        "--cpus", type=float, default=1.0, help="docker --cpus (solver always runs serial)"
    )
    p.add_argument(
        "--cpuset", default=None, help="optional docker --cpuset-cpus, e.g. 2, to pin the run"
    )
    p.add_argument("--memory-gb", type=int, default=4)
    p.add_argument("--stage-timeout-min", type=float, default=30.0, help="per container step")
    p.add_argument("--speed", type=float, default=45.0, help="freestream speed, m/s")
    p.add_argument(
        "--max-iterations", type=int, default=2000, help="simpleFoam endTime (iteration cap)"
    )
    p.add_argument(
        "--stop-residual",
        type=float,
        default=1e-5,
        help="SIMPLE residualControl for p, U, k, omega",
    )
    p.add_argument(
        "--map-method",
        default="mapNearest",
        choices=["mapNearest", "interpolate", "cellPointInterpolate"],
    )
    p.add_argument(
        "--window",
        type=int,
        default=Rule.window,
        help="convergence rule: coefficient window, iterations",
    )
    p.add_argument(
        "--residual-tol",
        type=float,
        default=Rule.residual,
        help="convergence rule: initial residuals",
    )
    p.add_argument(
        "--coef-rel-tol", type=float, default=Rule.coef_rel, help="convergence rule: Cl/Cd band"
    )
    p.add_argument("--wall-size-mm", type=float, default=mesh2d.MeshSettings.wall_size * 1e3)
    p.add_argument(
        "--growth", type=float, default=mesh2d.MeshSettings.growth, help="mesh size gradient dh/dd"
    )
    p.add_argument("--min-cells", type=int, default=5_000)
    p.add_argument("--max-cells", type=int, default=60_000)
    args = p.parse_args(argv)
    try:
        args.delta_list = [float(x) for x in args.deltas.split(",") if x.strip()]
    except ValueError:
        p.error(f"--deltas must be comma-separated numbers, got {args.deltas!r}")
    if (
        not args.delta_list
        or any(d == 0.0 for d in args.delta_list)
        or len(set(args.delta_list)) != len(args.delta_list)
    ):
        p.error("--deltas must be non-empty, unique and exclude 0 (the baseline is always run)")
    if args.max_iterations <= args.window:
        p.error("--max-iterations must exceed --window")
    return args


def environment_info() -> dict:
    import gmsh
    import numpy

    cpu = ""
    try:
        for ln in Path("/proc/cpuinfo").read_text().splitlines():
            if ln.startswith("model name"):
                cpu = ln.split(":", 1)[1].strip()
                break
    except OSError:
        pass
    sources = sorted((ROOT / "simulation").glob("*.py")) + [ROOT / "geometry" / "wings.py"]
    return {
        "python": sys.version.split()[0],
        "platform": platform.platform(),
        "cpu_model": cpu,
        "gmsh": gmsh.__version__,
        "numpy": numpy.__version__,
        "source_sha256": {
            p.relative_to(ROOT).as_posix(): sha256_file(p) for p in sources if p.is_file()
        },
    }


def main(argv=None) -> int:
    args = parse_args(argv)
    out = args.out.expanduser().resolve()
    if out.exists() and (not out.is_dir() or any(out.iterdir())):
        print(f"error: --out {out} must be a new or empty directory", file=sys.stderr)
        return 1
    out.mkdir(parents=True, exist_ok=True)

    rule = Rule(window=args.window, residual=args.residual_tol, coef_rel=args.coef_rel_tol)
    data: dict = {
        "schema": SCHEMA,
        "status": "running",
        "ok": False,
        "problems": [],
        "started_utc": utc_now(),
        "argv": sys.argv if argv is None else ["simulation/benchmark.py", *argv],
        "mode": "mesh-only" if args.mesh_only else "full",
        "geometry": {},
        "meshes": {},
        "cases": {},
        "comparisons": [],
    }
    results = Results(out, data)
    t_start = time.perf_counter()
    try:
        data["environment"] = environment_info()
        results.save()
        _run(args, out, rule, results)
    except KeyboardInterrupt:
        data["problems"].append("interrupted by user")
    except Exception as exc:  # noqa: BLE001 - record failures from native Gmsh and Docker
        data["problems"].append(f"{type(exc).__name__}: {exc}")
        data["traceback"] = traceback.format_exc()
    data["finished_utc"] = utc_now()
    data["total_wall_s"] = time.perf_counter() - t_start

    failed = bool(data["problems"]) or any(c.get("status") != "ok" for c in data["cases"].values())
    if args.mesh_only:
        data["status"] = "failed" if failed else "mesh-only"
        data["ok"] = not failed
        code = 1 if failed else 0
    elif failed:
        data["status"], code = "failed", 1
    elif not all(c["convergence"]["converged"] for c in data["cases"].values()):
        data["status"], code = "not-converged", 2
        data["problems"].append(
            "one or more runs did not satisfy the convergence rule; comparisons are not valid"
        )
    else:
        data["status"], data["ok"], code = "ok", True, 0
    results.save()
    _print_summary(data, out)
    return code


def _run(args, out: Path, rule: Rule, results: Results) -> None:
    data = results.data
    print("[geometry] importing geometry.wings.rear_profile", flush=True)
    from geometry.wings import rear_profile

    deltas = [0.0, *args.delta_list]
    polys: dict[float, dict] = {}
    for d in deltas:
        prof = rear_profile(flap_delta_deg=d)
        p, report = mesh2d.validate_profile(prof)
        report["sha256"] = mesh2d.profile_digest(prof)
        data["geometry"][tag(d)] = {"delta_deg": d, **report}
        polys[d] = p
        print(f"[geometry] {tag(d)}: slot min gap {report['slot_min_gap_mm']:.2f} mm", flush=True)
        if report["slot_min_gap_mm"] <= 12.0:
            data["problems"].append(
                f"{tag(d)}: slot gap {report['slot_min_gap_mm']:.2f} mm is not > 12 mm"
            )

    ref = mesh2d.reference_from(polys[0.0])
    ms = dataclasses.replace(
        mesh2d.MeshSettings(), wall_size=args.wall_size_mm * 1e-3, growth=args.growth
    )
    flow = foamcase.Flow(speed=args.speed)
    force_ref = foamcase.ForceReference(
        l_ref=ref.chord,
        a_ref=ref.chord * ms.span,
        cofr=(ref.x_le + 0.25 * ref.chord, ref.y_mid, 0.0),
        mag_u_inf=flow.speed,
        rho_inf=flow.rho,
    )
    controls = foamcase.SolverControls(
        max_iterations=args.max_iterations, stop_residual=args.stop_residual
    )
    data["settings"] = {
        "frame": "OpenFOAM (x, y) = CAD (x, z) / 1000; one cell in z over span; flow +x; Cl along +y (CAD up), "
        "so negative Cl is downforce",
        "reference_from_baseline": ref.as_dict(),
        "force_reference": force_ref.as_dict(),
        "flow": flow.as_dict(),
        "turbulence": "kOmegaSST, nutUSpaldingWallFunction / omegaWallFunction / kqRWallFunction on foils",
        "solver": {
            **controls.as_dict(),
            "algorithm": "simpleFoam SIMPLEC (consistent yes)",
            "parallel": False,
        },
        "mesh": ms.as_dict(),
        "map_method": args.map_method,
        "convergence_rule": {**dataclasses.asdict(rule), "description": rule.describe()},
    }
    results.save()

    ctx = {
        "out": out,
        "results": results,
        "mesh_settings": ms,
        "flow": flow,
        "force_ref": force_ref,
        "controls": controls,
        "rule": rule,
    }
    if not args.mesh_only:
        dock = Docker(
            args.image,
            out,
            args.cpus,
            args.cpuset,
            args.memory_gb,
            int(args.stage_timeout_min * 60),
        )
        ctx["docker"] = dock
        print("[preflight] docker image and OpenFOAM environment", flush=True)
        data["docker"] = docker_preflight(dock, out)
        results.save()

    for d in deltas:
        t = tag(d)
        try:
            data["meshes"][t] = make_mesh(t, d, polys[d], ref, args, ctx)
        except Exception as exc:  # noqa: BLE001 - preserve other mesh results on failure
            data["meshes"][t] = {
                "delta_deg": d,
                "status": "failed",
                "error": f"{type(exc).__name__}: {exc}",
            }
            data["problems"].append(f"mesh {t} failed")
        results.save()
    if args.mesh_only:
        return

    def attempt(name: str, kind: str, d: float, needs: list[str]) -> dict | None:
        mesh = data["meshes"][tag(d)]
        blocked = [n for n in needs if data["cases"].get(n, {}).get("status") != "ok"]
        if mesh["status"] != "ok" or blocked:
            why = f"mesh {tag(d)} failed" if mesh["status"] != "ok" else f"requires {blocked}"
            data["cases"][name] = {"kind": kind, "delta_deg": d, "status": "skipped", "error": why}
            data["problems"].append(f"case {name} skipped: {why}")
            results.save()
            return None
        try:
            rec = run_case(name, kind, d, mesh, args, ctx)
        except Exception as exc:  # noqa: BLE001 - record the failed case and skip dependants
            rec = data["cases"].setdefault(name, {"kind": kind, "delta_deg": d})
            rec["status"] = "failed"
            rec["error"] = f"{type(exc).__name__}: {exc}"
            data["problems"].append(f"case {name} failed")
            print(f"[case {name}] FAILED: {exc}", flush=True)
        rec["name"] = name
        results.save()
        return rec if rec["status"] == "ok" else None

    baseline = f"baseline_{tag(0.0)}"
    ctx["baseline"] = baseline
    base = attempt(baseline, "cold", 0.0, [])
    for d in args.delta_list:
        cold = attempt(f"cold_{tag(d)}", "cold", d, [])
        warm = attempt(f"warm_{tag(d)}", "warm", d, [baseline])
        if base and cold and warm:
            data["comparisons"].append(compare(d, cold, warm, base))
            results.save()


def _print_summary(data: dict, out: Path) -> None:
    print("\n== summary ==")
    for name, c in data["cases"].items():
        if c.get("status") != "ok":
            print(f"{name:18s} {c.get('status')}: {c.get('error', '')}")
            continue
        conv = c["convergence"]
        f = c["final"]["total"]
        print(
            f"{name:18s} its={c['solver']['iterations_run']:5d} ({c['solver']['stopped_by']}) "
            f"conv@{conv['iteration'] if conv['converged'] else '-':>5} "
            f"t_conv={conv['solver_execution_s'] if conv['converged'] else float('nan'):7.2f}s "
            f"Cl={f['Cl']:+.5f} Cd={f['Cd']:.5f}"
        )
    for cmp in data["comparisons"]:
        s = cmp["solver_execution_s_to_converge"]["cold_over_warm"]
        it = cmp["iterations_to_converge"]["cold_over_warm"]
        print(
            f"delta {cmp['delta_deg']:+.2f}: valid={cmp['valid']} same_mesh={cmp['same_polyMesh']} "
            f"iterations cold/warm={it if it is None else round(it, 3)} solver-time cold/warm={s if s is None else round(s, 3)}"
        )
    for p in data["problems"]:
        print("problem:", p)
    print(f"status={data['status']}  results: {out / 'results.json'}")


if __name__ == "__main__":
    sys.exit(main())
