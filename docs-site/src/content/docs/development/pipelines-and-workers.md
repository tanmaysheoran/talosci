---
title: Pipelines and workers
description: Extend the talos.yaml schema, gates and runner, add a solver worker, and understand executors, cache keys and compute budgets.
sidebar:
  order: 5
---

The pipeline layer turns `talos.yaml` into a cached, audited DAG of worker calls. It lives in `python/talos_ci/pipeline/` and `python/talos_ci/workers/` and needs the `ci` extra. For the derivation and caching model, read the [pipelines](/handbook/pipelines/) and [audit](/handbook/audit/) handbook chapters.

## Modules

| Module | Responsibility |
| --- | --- |
| `pipeline/schema.py` | Pydantic models (`PipelineConfig`, `StageConfig`, `GateConfig`, `BudgetsConfig`, `ProjectConfig`), `@profile.<key>` resolution, deterministic topological order |
| `pipeline/runner.py` | `run_pipeline`: input resolution, derivation keys, cache lookup, worker calls, output ingest, budget checks, commits |
| `pipeline/gates.py` | Gate evaluation with a restricted AST interpreter, including baseline comparisons |
| `workers/__init__.py` | `WorkerSpec`, `WorkerContext`, `WorkerResult`, `WorkerRuntime`, entry-point lookup |
| `workers/*.py` | Built-in workers: geometry, NeuralFoil aero, OpenFOAM, OpenFOAM case, aero map, LapSim (see the [CFD and LapSim chapter](/handbook/solvers/)) |
| `workers/docker_runner.py`, `workers/slurm_runner.py` | Container and Slurm execution for OpenFOAM steps |
| `worker_agent.py` | Remote worker daemon behind `talos worker start` |

## Schema changes

`PipelineConfig.stages` maps stage names to `StageConfig` (`worker`, `depends_on`, `inputs`, `params`, `outputs`). Any string can be `@profile.<key>`, which is resolved from the selected profile, so profiles can switch workers or parameters.

Stage inputs accept four forms, all resolved in `_resolve_input_ref`:

| Form | Example | Cache key uses |
| --- | --- | --- |
| Upstream output | `geometry.mesh` | The upstream output's artifact ID |
| Workspace file | `params/wing.yaml` | The file's artifact ID |
| YAML section | `params/vehicle.yaml#chassis_aero` | BLAKE3 of the canonical JSON of that section |
| Folder | `cases/motorbike/` | A `talos.directory.v1` manifest of member artifacts |

When you add a field, give it a default so existing `talos.yaml` files still validate. If the field changes what a stage computes, it must also change the stage's cache key (see below). Topological ordering breaks ties by sorted name, so keep new ordering logic deterministic.

## Cache keys

For each stage the runner calls `derivation_key(stage, key_inputs, key_params, solver_digest)`. That function serializes its arguments with sorted keys and calls the Rust `compute_derivation_key`. A matching derivation means a cache hit: outputs are restored from the recorded artifacts, and the stage costs 0 ATR units.

Follow these rules:

- **Anything that changes outputs must be in the key.** This includes inputs, resolved parameters and the worker digest. The runner already adds the regulation profile and custom regulations to the `geometry` stage's parameters for this reason.
- **Bump the digest when behavior changes.** `WorkerSpec.digest` (for example `"talos-geometry:v0.1.0:naca4-endplate-canon"`) is the cache contract. Changing a worker's numerics without changing its digest returns stale cached results.
- **Prefer selectors to whole files.** A `#section` input keeps unrelated edits to a shared YAML file from invalidating the cache.

## Gates

Gates are `assert` expressions evaluated by `safe_eval_assertion`, which walks a whitelisted Python AST and never calls `eval()`. Expressions can read `metrics`, `delta`, `compute` and `budgets`, plus the literals `true`, `false` and `null`. With `compare_to: <rev>`, the evaluator loads that revision's derivation metrics for the same stage and fills `delta` with numeric differences. `severity` is `fail` or `warn`. Only failures make `PipelineRunReport.passed` false.

To support a new operator, add it to `_CMP_OPS`, `_BIN_OPS` or `_UNARY_OPS` in `gates.py`. Do not allow attribute access beyond the read-only `_AttrDict` view, and do not allow function calls.

## Adding a worker

A worker is a function `(WorkerContext) -> WorkerResult` plus a `WorkerSpec` registered under the `talos_ci.workers` entry-point group.

```python
from talos_ci.workers import WorkerContext, WorkerResult, WorkerSpec

SPEC = WorkerSpec("my_package.drag:run", "my-drag-model:v1", extra="ci")

def run(ctx: WorkerContext) -> WorkerResult:
    mesh = ctx.inputs["mesh"]
    out = ctx.outputs["polar"]
    out.parent.mkdir(parents=True, exist_ok=True)
    # ... compute and write every declared output ...
    return WorkerResult(
        metrics={"cd": 0.42},
        solver_name="My drag model",
        solver_version="1",
        solver_digest=SPEC.digest,
        atr_units=0.0,
    )
```

```toml
[project.entry-points."talos_ci.workers"]
"my_team.drag" = "my_package.drag:SPEC"
```

Checklist:

- Register built-in workers in the root `pyproject.toml`, which points at constants in `talos_ci/workers/__init__.py`. Other packages register their own entry points (see [Plugins and MCP](/development/plugins-and-mcp/)).
- Keep heavy imports inside the worker module. `get_worker_digest` reads only the spec, and the module is imported only on a cache miss. `WorkerSpec.extra` names the extra checked by `require_extra` before import.
- Write every declared output. The runner fails the stage if an output file is missing, then ingests each output into the repository.
- Use `ctx.runtime` when it is set: `log` for log lines, `emit_telemetry` for live residuals and coefficients, and `cancel` (a `threading.Event`) to stop early by raising `RunCancelledError`.
- Set `hosted=False` for workers that need Docker or Slurm. The server's `check_worker_policy` then refuses those stages on a hosted server unless Docker workers are allowed or a remote worker is online. Stages with `dry_run` in their parameters are exempt.

## Executors

`WorkerRuntime.executor` selects where OpenFOAM steps run: `docker`, `slurm` or `local`. In `aero_openfoam.py`, `_exec_step` calls `slurm_runner.run_slurm_step` for Slurm and `docker_runner.run_container` otherwise.

- **Docker** (`docker_runner.py`) enforces an image allowlist and CPU, memory and time limits. It checks a mount sentinel, kills containers on cancel, and cleans up orphaned containers when the server starts. The server runs Docker workers only with `--allow-docker-workers`.
- **Slurm** (`slurm_runner.py`) writes an `sbatch` script and streams the job log. It uses `squeue` for status, `sacct` for the exit state when available, and `scancel` for cancellation. `--slurm-runtime` selects `apptainer`, `singularity`, `docker` or `native`.

The server's `--worker-mode` (`local`, `hybrid`, `remote`) decides whether heavy runs stay on the server or go to the remote pool.

## Remote worker protocol

`TalosWorkerAgent` in `worker_agent.py` calls these `/api/workers` endpoints (`server/workers_api.py`):

1. `POST /register` sends its executor, tags, CPUs, memory and images.
2. `POST /poll` leases a job. The response includes a `lease_token`.
3. While the job runs, `POST /{worker_id}/heartbeat` keeps the lease alive. `POST /jobs/{run_id}/events` streams events, logs and telemetry.
4. `POST /jobs/{run_id}/complete` reports the result.

Leases expire after `worker_lease_ttl_s` (60 s by default), and the server checks for expired leases every 15 seconds. Workers authenticate with a bearer token or the `X-Talos-Worker-Secret` header. Before running, the agent pulls the snapshot through the `/v1` HTTP remote into a warm cache (`~/.cache/talos-worker` by default), copies it into a scratch workspace, and calls `run_pipeline`.

## Budgets and audit records

`budgets` in `talos.yaml` has three fields:

- `run_max_atr_units` caps runs by humans and CI.
- `agent_max_atr_units` caps runs where `actor_type="agent"`.
- `monthly_atr_cap` is used for utilization reports, not enforced by the runner.

An explicit `max_atr_units`, such as `talos run --max-atr`, overrides the cap. The runner checks the total after each stage and raises once the total exceeds the cap. In accounts mode, the server also applies per-user and per-project quotas in `enforce_run_quota`.

Each computed stage records a derivation with its inputs, parameters, solver identity, outputs, metrics, a `compute` receipt (wall time, CPU hours, mesh cells, ATR units) and the actor. `talos-core` appends every derivation and snapshot to the hash-chained ledger in `.talos/audit/ledger.sqlite`, which `talos audit verify` checks.

## Related

- [Handbook: pipelines](/handbook/pipelines/)
- [Handbook: CFD and LapSim](/handbook/solvers/)
- [Handbook: audit](/handbook/audit/)
- [Configuration reference](/reference/configuration/)
