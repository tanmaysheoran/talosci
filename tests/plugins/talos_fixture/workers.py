import json

import yaml
from talos_ci import generate_wing_stl
from talos_ci.workers import WorkerResult


def _result(metrics, name):
    return WorkerResult(
        metrics=metrics,
        solver_name=name,
        solver_version="1.0",
        solver_digest=f"{name}:v1",
        atr_units=0.001,
    )


def _write(ctx, output, payload):
    path = ctx.outputs[output]
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(payload, sort_keys=True) + "\n")


def run_mesh(ctx):
    panel = yaml.safe_load(ctx.inputs["spec"].read_text())["panel"]
    path = ctx.outputs["mesh"]
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(
        generate_wing_stl(
            span_mm=panel["span_mm"],
            flap_aoa_deg=panel["tilt_deg"],
            span_segs=panel["segments"],
            chord_segs=8,
        )
    )
    metrics = {
        "span_mm": float(panel["span_mm"]),
        "tilt_deg": float(panel["tilt_deg"]),
        "triangle_count": (path.stat().st_size - 84) // 50,
        "limit_mm": ctx.params.get("_limit_mm"),
    }
    if "report" in ctx.outputs:
        _write(ctx, "report", metrics)
    return _result(metrics, "fixture-mesh")


def run_load(ctx):
    panel = yaml.safe_load(ctx.inputs["spec"].read_text())["panel"]
    load = round(ctx.params.get("pressure", 1.0) * panel["span_mm"] * panel["tilt_deg"] / 1e4, 6)
    if ctx.runtime:
        ctx.runtime.log(f"load {load}")
    _write(ctx, "result", {"load": load})
    return _result({"load": load, "converged": True}, "fixture-load")


def run_score(ctx):
    load = json.loads(ctx.inputs["load"].read_text())["load"]
    material = yaml.safe_load(ctx.inputs["material"].read_text())
    score = round(load / material["material"]["strength"], 6)
    _write(ctx, "result", {"score": score})
    return _result({"score": score}, "fixture-score")
