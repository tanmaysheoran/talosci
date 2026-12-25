# TalosCI (`talosci`) — Master Architecture & Implementation Plan

> **GNU AGPLv3 Open-Core Engineering VCS + Simulation CI/CD Platform for Motorsport**
>
> *Version control, content-addressed simulation lineage, physics regression gates, 3D/lap-time PR diffs, FIA ATR compute auditing, and first-class MCP tooling for LLM agents — built from the ground up for motorsport engineering.*

---

## 0. Architectural Overview (Two-Part Layered System)

TalosCI is designed as **two cleanly separated layers** backed by one shared Rust core:

```
┌──────────────────────────────────────────────────────────────────────────────┐
│  INTERFACES                                                                  │
│  ┌────────────────┐  ┌──────────────────────────┐  ┌──────────────────────┐  │
│  │  CLI (`talos`) │  │  Browser Review & Diff UI│  │  MCP Server          │  │
│  │  Python/Typer  │  │  React + TS + Three.js   │  │  Claude/OpenAI/etc.  │  │
│  └───────┬────────┘  └────────────┬─────────────┘  └──────────┬───────────┘  │
├──────────┴────────────────────────┴───────────────────────────┴──────────────┤
│  PART 2 — TALOS CI (Pipeline, Physics, Verification & Audit Layer)           │
│  • Declarative DAG & Regression Gates (`talos.yaml`)                         │
│  • Content-Addressed Stage Memoization (via Part 1 Derivations)              │
│  • Multi-Fidelity Workers: Geometry/STEP -> Fast Aero -> OpenFOAM -> AeroMap │
│  • Rust QSS Lap-Time Simulator (`talos-lapsim`: F1 + FSAE track suites)      │
│  • Tamper-Evident Compute & FIA ATR Audit Ledger + FSAE Design Event Report  │
├──────────────────────────────────────────────────────────────────────────────┤
│  PART 1 — TALOS VCS (Standalone Engineering VCS & Content-Addressed Store)   │
│  • Rust Core (`talos-core` + PyO3 bindings to Python)                        │
│  • FastCDC + BLAKE3 + Zstd Content-Addressed Chunk Store (`.talos/store`)    │
│  • Typed Engineering Object Model: Chunk, Artifact, Tree, Derivation,        │
│    Snapshot, Ref, Lock                                                       │
│  • SQLite Index, CoW/Hardlink Checkout, Sparse/Lazy Hydration, 3D/Param Diff │
│  • Pluggable Remotes (Local / S3 / R2 / MinIO / HTTP Sync Server)            │
└──────────────────────────────────────────────────────────────────────────────┘
```

**Design principle:** Part 1 (`Talos VCS`) is a standalone, general-purpose **Engineering Version Control System** that replaces Git + Git LFS + DVC with a single unified store. Part 2 (`Talos CI`) builds directly on Part 1's native `Derivation` and `Artifact` primitives to deliver domain-aware motorsport CI/CD, validation, visualization, and agentic workflows.

---

# PART 1: Talos VCS (The Base — Engineering Version Control & Content-Addressed Store)

## 1.1 Why Build a New VCS Instead of Wrapping Git + DVC?

| Capability | Plain Git | Git + LFS + DVC | **Talos VCS** |
|---|---|---|---|
| Large binary storage (STEP, STL, meshes, CFD) | Chokes (whole-blob packfiles, slow clones) | Split-brain (Git commits + `.dvc` pointers + LFS pointers) | **Native FastCDC content-defined chunking + BLAKE3 CAS** |
| Typed engineering artifacts | Blind (`blob` only) | Blind (`blob` only) | **First-class typed artifacts + extracted semantic metadata** |
| Simulation provenance / cache | None | External `dvc.lock` | **Native Nix-style `Derivation` objects inside the DAG** |
| Workspace checkout of multi-GB runs | Full copy | Manual `dvc pull` | **Instant CoW reflink / hardlink + lazy hydration** |
| Diffing CAD / setups / results | Text lines only | Metric JSON only | **Semantic param diff + 3D STL geometry diff + metric diff** |
| Binary CAD edit safety | Silent clobber / broken merge | None | **Native advisory/exclusive file locks + visual compare** |
| Regulatory / compute auditability | None | None | **Cryptographic provenance receipts baked into snapshots** |

*(Optional interoperability later: a thin `talos bridge github` reporter can post engineering PR summaries onto GitHub if a team keeps their non-engineering docs/code on GitHub, without coupling Talos VCS to Git's object format.)*

---

## 1.2 Storage Engine: FastCDC + BLAKE3 Content-Addressed Store (CAS)

Implemented in Rust (`crates/talos-core/src/cas/`):

- **Hash Function:** `BLAKE3` (256-bit, hex-encoded 64 chars). Multi-GB/s SIMD hashing, parallelizable on large meshes/CFD files.
- **Chunking Policy:**
  - Files $\le 64\text{ KiB}$ (YAML, JSON, solver dicts, scripts): stored as a single chunk.
  - Files $> 64\text{ KiB}$ (STEP, STL, meshes, Parquet, VTK): split using **FastCDC** (Content-Defined Chunking):
    - `min_size = 256 KiB`, `avg_size = 1 MiB`, `max_size = 4 MiB`.
    - Ensures local edits inside a 200MB binary artifact only create a handful of new chunks instead of re-storing the full 200MB.
- **Compression:** `zstd` (level 3 default). Skip compression automatically if a quick entropy check or extension allowlist (`.gz`, `.zst`, `.zip`, `.parquet`, `.png`) indicates pre-compressed data.
- **On-Disk Chunk Layout:**
  ```
  .talos/store/chunks/<hash[0..2]>/<hash[2..4]>/<blake3_hash>.chk
  ```
  Atomic writes via temp file + `fsync` + rename so interrupted runs never corrupt the store.
- **Mesh-Aware Encoding (`mesh-cells-v1`):** Binary STL files are stored through a lossless, byte-exact mesh codec that chunks by space instead of by file bytes, so dedup survives triangle reordering and `talos diff` only touches changed regions. Everything else (and any mesh that fails the round-trip check) uses the plain FastCDC path (`raw-cdc`). Full design, formats, tests and milestones: [`MESH_CODEC_PLAN.md`](./MESH_CODEC_PLAN.md).
- **Storage Layout Objects:** Because a file can now be stored in more than one encoding, the chunk list moves out of `Artifact` into a separate `Layout` object looked up by `content_hash` (see [`MESH_CODEC_PLAN.md` §3](./MESH_CODEC_PLAN.md)). This supersedes the inline `chunks` field shown in §1.3 and keeps artifact IDs independent of encoding.

---

## 1.3 Native Typed Engineering Object Model

All metadata objects are serialized deterministically (canonical JSON in v0.1 for human inspectability and debugging; binary CBOR optional later) and addressed by their `BLAKE3` hash.

### 1. `Artifact`
Represents a tracked file plus extracted engineering metadata:
```json
{
  "type": "artifact",
  "schema_version": 1,
  "kind": "cad.stl",
  "media_type": "model/stl",
  "size_bytes": 14820412,
  "content_hash": "<blake3 of full raw bytes>",
  "chunks": [
    { "hash": "<chunk_blake3>", "offset": 0, "size": 1048576, "compressed": true }
  ],
  "semantic_meta": {
    "triangle_count": 296408,
    "watertight": true,
    "bbox_min_mm": [-450.0, -750.0, 220.0],
    "bbox_max_mm": [120.0, 750.0, 890.0],
    "frontal_area_m2": 0.412,
    "volume_cm3": 4820.5
  }
}
```
**Built-in `ArtifactKind` Taxonomy:**
- `cad.step`, `cad.stl`, `cad.obj`
- `mesh.openfoam`, `mesh.vtk`
- `aero.map`, `aero.polar`
- `vehicle.setup`, `track.definition`
- `sim.lap_trace`, `sim.residuals`
- `config.pipeline`, `doc.report`
- `generic.text`, `generic.binary`

### 2. `Tree`
Immutable directory snapshot mapping workspace-relative POSIX paths to artifacts:
```json
{
  "type": "tree",
  "entries": [
    { "path": "talos.yaml", "artifact_id": "<blake3>", "mode": "0644", "hydration": "eager" },
    { "path": "cad/rear_wing.stl", "artifact_id": "<blake3>", "mode": "0644", "hydration": "eager" },
    { "path": "runs/cfd/field_0400.vtk", "artifact_id": "<blake3>", "mode": "0644", "hydration": "lazy" }
  ]
}
```
- `hydration: "lazy"` allows large CFD volume fields to remain part of the exact immutable snapshot without forcing every engineer who checks out that branch to materialize gigabytes locally.

### 3. `Derivation` *(The Core Link Between VCS & Simulation CI)*
Inspired by Nix derivations — an immutable provenance receipt tying inputs + solver + parameters $\rightarrow$ outputs + metrics + compute cost:
```json
{
  "type": "derivation",
  "derivation_key": "<blake3(stage + inputs + params + solver_digest)>",
  "stage": "aero_cfd",
  "profile": "cfd",
  "inputs": {
    "geometry": "<artifact_blake3>",
    "mesh_cfg": "<artifact_blake3>"
  },
  "params": { "velocity_ms": 50.0, "yaw_deg": 0.0, "ride_height_mm": 35.0 },
  "solver": {
    "name": "openfoam",
    "version": "v2406",
    "digest": "sha256:9f86d081884c7d659a2feaa0c55ad015..."
  },
  "outputs": {
    "aero_polar": "<artifact_blake3>",
    "residuals": "<artifact_blake3>",
    "surface_cp": "<artifact_blake3>"
  },
  "metrics": {
    "cl": -2.84,
    "cd": 0.91,
    "l_over_d": 3.12,
    "residual_p_final": 4.2e-5,
    "converged": true
  },
  "compute": {
    "wall_seconds": 1420.4,
    "cpu_core_hours": 3.15,
    "peak_ram_mb": 6420,
    "mesh_cells": 4200000,
    "atr_units": 0.42
  },
  "actor": { "type": "human", "id": "tanmay" },
  "created_at": "2026-12-20T14:22:10Z"
}
```

### 4. `Snapshot` (Commit)
```json
{
  "type": "snapshot",
  "parents": ["<parent_snapshot_blake3>"],
  "tree_id": "<tree_blake3>",
  "derivations": ["<derivation_blake3>"],
  "gate_summary": { "passed": 5, "warned": 1, "failed": 0 },
  "author": "tanmay",
  "actor_type": "human",
  "timestamp": "2026-12-20T14:30:00Z",
  "message": "Increase rear wing flap AoA +2.0 deg for Monaco test",
  "tags": ["monaco-candidate"]
}
```

### 5. `Ref` & `Lock`
- **Refs:** `refs/heads/<branch>`, `refs/tags/<tag>`, `HEAD` (symbolic ref or detached snapshot ID).
- **Locks:** Explicit advisory/exclusive locks on non-mergeable binary CAD paths (`cad/front_wing.step`), storing `{ path, owner, branch, acquired_at, reason }`.

---

## 1.4 On-Disk Repository Layout & SQLite Index

```
my-race-car/
├── .talos/
│   ├── config.toml            # repo settings, remotes, offline flag, telemetry opt-in (default: false)
│   ├── HEAD                   # "ref: refs/heads/main" or detached snapshot hash
│   ├── index.sqlite           # WAL-mode SQLite index (refs, staging, cache lookup, lineage, locks)
│   ├── audit/
│   │   └── ledger.sqlite      # append-only hash-chained compute & FIA ATR audit ledger
│   └── store/
│       ├── chunks/<ab>/<cd>/<hash>.chk
│       └── objects/<ab>/<cd>/<hash>.json
├── .talosignore               # glob patterns excluded from workspace scan
├── talos.yaml                 # Part 2 pipeline, gates & compute budgets
├── params/
│   ├── wing.yaml
│   └── vehicle.yaml
└── cad/
    └── rear_wing.stl
```

**SQLite Index Tables (`index.sqlite`):**
- `working_stat(path PRIMARY KEY, mtime_ns, size_bytes, artifact_id, hydrated)` — fast-path `talos status` without re-hashing unchanged multi-GB files.
- `staging(path PRIMARY KEY, artifact_id, hydration, op)` — staged adds/modifications/deletes.
- `refs(name PRIMARY KEY, target_snapshot_id, updated_at)`
- `snapshots(id PRIMARY KEY, tree_id, author, actor_type, message, timestamp, gate_status)`
- `snapshot_parents(snapshot_id, parent_id, ord)`
- `derivations(id PRIMARY KEY, derivation_key UNIQUE, stage, profile, solver_digest, metrics_json, compute_json, created_at)` — **O(1) cache lookup** by `derivation_key`!
- `derivation_edges(derivation_id, direction, name, artifact_id)` — enables instant backward/forward `talos lineage` graph traversal.
- `locks(path PRIMARY KEY, owner, branch, reason, acquired_at)`

---

## 1.5 Workspace Operations, Typed Diffing & Conflict Semantics

1. **Zero-Copy Checkout (`talos checkout <ref>`):**
   - Prefer filesystem CoW reflink (`FICLONE` on btrfs/xfs) $\rightarrow$ read-only hardlink (for immutable outputs) $\rightarrow$ streaming chunk reassembly fallback.
   - `--lazy`: writes `.talos-stub` markers (or skips writing) for `hydration=lazy` artifacts above a configurable size threshold (default `50 MiB`); `talos hydrate <path>` fetches & materializes on demand.
2. **Typed Semantic Diff (`talos diff <revA> <revB>`):**
   - **YAML / JSON (`vehicle.setup`, `params/*.yaml`):** Structured key-path diff showing exact old/new numbers and `% delta` (e.g., `rear_wing.flap_aoa_deg: 18.0 -> 20.0 (+11.1%)`).
   - **3D Meshes (`cad.stl`, tessellated `cad.step`):** Computed in Rust (`talos-core/src/geom_diff.rs`):
     - Bounding-box deltas (`dx, dy, dz` mm)
     - Frontal area & volume delta (`%`)
     - Watertightness / manifold check regression
     - Sampled approximate symmetric Hausdorff / signed surface deviation stats (`max_dev_mm`, `p95_dev_mm`, `mean_dev_mm`) + per-vertex deviation array exported for the Three.js heatmap!
   - **Derivations & Metrics:** Side-by-side table of aero coefficients, solver convergence, and lap-time/sector deltas.
3. **Honest Merge Strategy (`talos merge <branch>`):**
   - Text/YAML/JSON files: deterministic 3-way structured/line merge.
   - Binary CAD/mesh files: **Never attempt destructive byte-level 3-way merging** (topological naming problem). Instead, mark a typed binary conflict and let the engineer inspect both versions overlaid in 3D via `talos ui` and choose `talos resolve <path> --ours | --theirs`.

---

## 1.6 Remote Sync Architecture (Pluggable Backends)

Implemented cleanly behind a Rust `RemoteBackend` trait (Phase 4):
- **Object Storage Backends (via `object_store` crate):** Local filesystem remote, Amazon S3, Cloudflare R2, MinIO (zero server ops needed for teams!).
- **Talos Remote HTTP API (optional FastAPI sync service for teams & Open Commons):**
  - `POST /v1/chunks/missing` — client sends batch of BLAKE3 chunk hashes; server replies with only missing ones (dedup over the wire).
  - `PUT /v1/chunks/{hash}` — stream compressed chunk bytes.
  - `POST /v1/refs/update` — atomic compare-and-swap (CAS) ref update + lock enforcement.

---

## 1.7 Part 1 CLI Reference (`talos`)

```bash
talos init [--offline]                     # Initialize .talos/ repository
talos status                               # Fast mtime/size workspace diff + active locks
talos add <paths...> [--lazy]              # Chunk, hash, classify & stage artifacts
talos commit -m "<msg>"                    # Create immutable Snapshot + link derivations
talos log [--graph] [--limit N]            # Snapshot DAG history with gate badges
talos branch [name] [-d name]              # Create / list / delete branches
talos checkout <ref> [--lazy]              # Materialize snapshot via CoW/hardlink
talos diff <revA> <revB> [--json]          # Semantic param + 3D geometry + metric diff
talos merge <branch>                       # Structured merge + explicit binary conflict flow
talos resolve <path> --ours|--theirs       # Resolve binary CAD conflict
talos lock <path> [-m "reason"]            # Acquire CAD checkout lock
talos unlock <path>                        # Release lock
talos hydrate <paths...>                   # Materialize lazy artifacts locally
talos lineage <artifact-or-metric>         # Trace backward/forward through Derivation DAG
talos push / pull / clone <remote>         # Deduplicated chunk & ref sync (Phase 4)
talos gc [--dry-run]                       # Mark-and-sweep unreferenced chunks/objects
```

---

# PART 2: Talos CI (Pipeline, Physics Engine, Gates, Diff UI & MCP Layer)

Built directly on top of Part 1's `Artifact` + `Derivation` + `Snapshot` engine.

## 2.1 Declarative Pipeline & Gate Config (`talos.yaml`)

```yaml
version: 1
project:
  name: fsae-2026-car
  regulation_profile: fsae-2026     # fsae-2026 | f1-2026 | gt3

budgets:
  run_max_atr_units: 5.0
  agent_max_atr_units: 1.0          # Stricter automatic cap for LLM-agent runs
  monthly_atr_cap: 50.0

profiles:
  fast:                             # Instant PR / iteration profile (< 5 seconds)
    aero_worker: neuralfoil_vlm
    circuits: [fsae_skidpad, fsae_accel, fsae_autocross, monza, spa, monaco]
  cfd:                              # Full Dockerized OpenFOAM profile
    aero_worker: openfoam_docker
    solver_image: "opencfd/openfoam-default:2406@sha256:..."
    circuits: [fsae_skidpad, fsae_accel, fsae_autocross, fsae_endurance, monza, spa, monaco]

stages:
  geometry:
    worker: talos.workers.geometry
    inputs:
      spec: params/wing.yaml        # Parametric generator OR existing cad/rear_wing.stl/.step
    outputs:
      mesh: build/rear_wing.stl
      report: build/geometry_check.json

  aero:
    worker: "@profile.aero_worker"
    depends_on: [geometry]
    inputs:
      mesh: geometry.mesh
      spec: params/wing.yaml
    params:
      velocity_ms: 30.0
      ride_heights_mm: [25, 35, 45]
      yaw_angles_deg: [0, 5]
    outputs:
      polar: build/aero_polar.json
      residuals: build/residuals.json

  aero_map:
    worker: talos.workers.aero_map
    depends_on: [aero]
    inputs:
      polar: aero.polar
      vehicle: params/vehicle.yaml
    outputs:
      map: build/aero_map.json

  lap_sim:
    worker: talos.workers.lapsim_rust
    depends_on: [aero_map]
    inputs:
      aero_map: aero_map.map
      vehicle: params/vehicle.yaml
    params:
      circuits: "@profile.circuits"
    outputs:
      results: build/lap_results.json
      traces: build/lap_traces.parquet

gates:
  - name: geometry_watertight
    stage: geometry
    assert: "metrics.watertight == true"
    severity: fail

  - name: legality_box_compliant
    stage: geometry
    assert: "metrics.legality_violations == 0"
    severity: fail

  - name: solver_converged
    stage: aero
    assert: "metrics.converged == true and metrics.residual_p_final < 1e-4"
    severity: fail

  - name: aero_balance_window
    stage: aero_map
    assert: "43.0 <= metrics.front_balance_pct <= 47.0"
    severity: warn

  - name: weighted_lap_improvement
    stage: lap_sim
    compare_to: main
    assert: "delta.weighted_lap_time_s <= 0.0"
    severity: fail

  - name: atr_budget_compliance
    stage: pipeline
    assert: "compute.atr_units <= budgets.run_max_atr_units"
    severity: fail
```

---

## 2.2 DAG Execution & Content-Addressed Memoization

When a user (or CI or MCP agent) runs `talos run --profile fast`:
1. Parse `talos.yaml`, validate acyclic DAG via topological sort.
2. For each stage in topological order:
   - Resolve upstream input `Artifact` hashes + canonicalized `params` + pinned `solver_digest`.
   - Compute `derivation_key = blake3(stage, inputs, params, solver_digest)`.
   - **Cache Lookup:** Query `.talos/index.sqlite` (`derivations` table) — and remote cache if configured.
     - **CACHE HIT:** Reuse output `Artifact` IDs and `metrics` immediately (0 ms compute!).
     - **CACHE MISS:** Execute worker (local Python/Rust or Docker container with CPU/RAM caps), ingest output artifacts into CAS, record immutable `Derivation` object, and append compute receipt to the Audit Ledger.
3. Evaluate all declarative `gates` (against both absolute thresholds and optional `compare_to` baseline branch like `main`), returning exit code `0` (pass/warn) or `1` (fail) — usable directly as a local check or CI merge gate.
4. Optionally attach derivations directly to the next `talos commit` (or run `talos run --commit -m "..."`).

**Real-world invalidation payoff:**
- Change tire grip or gear ratios in `params/vehicle.yaml` $\rightarrow$ `geometry`, `aero`, and `aero_map` are **100% cache hits**; only `lap_sim` runs (in < 20 ms).
- Change rear-wing flap angle in `params/wing.yaml` $\rightarrow$ `geometry -> aero -> aero_map -> lap_sim` cleanly re-runs and records a full linked lineage chain.

---

## 2.3 Motorsport Physics Workers & Rust Lap-Time Simulator

### 1. Geometry Inspector & Parametric Wing Generator (`python/talos_ci/workers/geometry.py`)
- **Two input modes:**
  1. *Bring-your-own CAD:* Import `.stl` / `.obj` natively (`trimesh`) or `.step` (via optional `cadquery` / `OCP` tessellation).
  2. *Parametric Multi-Element Wing Generator:* Generates a clean, watertight 3D multi-element motorsport wing (mainplane + flap + endplates from NACA / Selig airfoil coordinates, span, chord, flap AoA, slot gap, overlap) directly from `params/wing.yaml` — lets anyone test the entire TalosCI loop in 10 seconds with zero paid CAD tools.
- Runs automated engineering checks: watertightness, manifoldness, bounding box, frontal area, and configurable **FIA / FSAE Legality Box** compliance.

### 2. Multi-Fidelity Aerodynamics Workers
- **Fast Fidelity (`fast` profile — < 2 seconds):**
  - Uses **NeuralFoil** (fast neural-net XFOIL surrogate built on real XFoil physics) / 3D finite-wing Prandtl / lifting-line corrections + ground-effect ride-height scaling & multi-element slot interaction model.
  - Gives physically realistic $C_L, C_D, C_m$, stall behavior, and ride-height sensitivity instantaneously on every PR/experiment!
- **High Fidelity (`cfd` profile — Dockerized OpenFOAM, Phase 4):**
  - Invokes pinned OpenFOAM Docker image (`opencfd/openfoam-default`) with automated case generation (`blockMesh`, `snappyHexMesh`, `checkMesh`, `simpleFoam`).
  - Pre-solve mesh quality gate (`maxNonOrtho < 65`, `maxSkewness < 4.0`).
  - Live stdout residual parser (`p`, `Ux`, `Uy`, `Uz`, `k`, `omega`) streamed via WebSocket to the UI + force-coefficient convergence check over the final N iterations.
  - Exports lightweight surface pressure (`Cp`) & streamline VTK summary for 3D UI visualization, while marking heavy volume fields `hydration=lazy`.

### 3. Aero Map Compiler (`python/talos_ci/workers/aero_map.py`)
- Compiles sweep outputs into a smooth response surface: $C_L(h_f, h_r, \beta)$, $C_D(h_f, h_r, \beta)$, and aerodynamic balance (`front_balance_pct` / CoP location).

### 4. Rust QSS Lap-Time Simulator (`crates/talos-lapsim/`, exposed via PyO3)
- Written in **pure Rust** for deterministic speed (< 20 ms per circuit, enabling instant multi-circuit PR gates and 100-point parameter sweeps).
- **Physics Model:**
  - Curvature-based track discretization (`s`, `kappa(s)`, elevation/banking optional, sector boundaries).
  - Quasi-steady-state G-G-V envelope solver:
    - Speed-dependent aerodynamic downforce & drag interpolated from the `AeroMap` ($F_z = mg + \frac{1}{2}\rho v^2 S C_L$, $F_d = \frac{1}{2}\rho v^2 S C_D$).
    - Nonlinear load-sensitive tire model ($\mu(F_z) = \mu_0 - k_\mu (F_z - F_{z0})$) + front/rear aero-balance understeer/oversteer grip penalty.
    - Powertrain torque/power curve + drag-limited $v_{\max}$ + braking limit.
    - Exact Apex identification $\rightarrow$ Forward integration (acceleration-limited) + Backward integration (braking-limited) $\rightarrow$ `min(v_fwd, v_bwd)` profile.
  - Outputs: total lap time, sector times, top speed, min corner speeds, full distance-aligned trace (`distance_m, speed_ms, ax_g, ay_g, downforce_n, drag_n, throttle, brake`).
- **Built-In Circuit Library (`assets/tracks/`):**
  - **F1 Suite:** `monza` (low-drag), `spa` (balanced aero efficiency), `monaco` (max downforce / low-speed mechanical grip).
  - **Formula Student / FSAE Suite:** `fsae_skidpad`, `fsae_accel_75m`, `fsae_autocross` (FSG-style tight technical lap), `fsae_endurance`.

### 5. Golden-Fixture Physics Validation Suite (`tests/benchmarks/`)
- Automated CI parity checks so physics never silently drift:
  - Analytical Skidpad steady-state time & 75m Acceleration integration verified against closed-form formulas ($< 0.1\%$ tolerance).
  - NACA 0012 & NACA 2412 airfoil polar verification against NASA reference data.
  - Deterministic Rust $\leftrightarrow$ Python bit-identical hash & lap-time repeatability checks.
  - Optional/nightly OpenFOAM Ahmed body (25° slant) $C_D$ benchmark.

---

## 2.4 Immutable Compute & FIA ATR Audit Ledger + FSAE Design Event Pack

- **Tamper-Evident Ledger (`.talos/audit/ledger.sqlite`):**
  - Append-only event table where each entry hashes the previous entry:
    `event_hash = blake3(prev_event_hash || timestamp || actor || snapshot_id || derivation_key || compute_json || gate_json)`
  - Tracks: commit/snapshot hash, actor (`human` / `ci` / `agent`), geometry BLAKE3 hash, mesh cell count, solver container digest, CPU-core-hours, **FIA ATR Allocation Units (AU)**, and gate outcomes.
  - `talos audit verify` walks the full chain and detects any tampering or unlogged edits.
  - `talos audit summary` shows budget utilization by branch, user, and AI agent.
- **FSAE Design Event Evidence Pack (`talos report --fsae-design <base> <head>`):**
  - Auto-generates a self-contained HTML/Markdown (and printable PDF) justification pack engineered specifically for **Formula Student Engineering Design Judges** (who are often F1 engineers):
    - Geometry change summary + legality compliance
    - Mesh quality & residual convergence proof
    - Aero coefficient & balance shift sensitivity
    - FSAE Skidpad / Accel / Autocross / Endurance lap-time delta justification
    - Cryptographic provenance table (exact artifact & solver hashes).

---

## 2.5 Browser Review & Diff UI (`web/` — React + TypeScript + Three.js)

Launched locally via `talos ui` (FastAPI serves the compiled SPA + REST endpoints + WebSocket live run logs over `.talos/`). Also buildable as a static read-only demo bundle for GitHub Pages / Cloudflare Pages!

**Strictly 4 high-impact views:**
1. **Snapshot Review / Diff View (Flagship Screen):**
   - **3D Geometry Diff Viewer (Three.js):** Base (translucent wireframe) vs Head (solid + optional Rust-computed surface deviation heatmap), toggle FIA/FSAE legality bounding box, camera presets (Front / Side / Isometric).
   - **Gate Scorecard & Aero Delta Banner:** Pass/Warn/Fail pills, $\Delta C_L$, $\Delta C_D$, $\Delta L/D$, Front Aero Balance shift, ATR cost.
   - **Multi-Circuit Lap & Sector Table + Speed/Delta-Time Trace Overlay:** Distance-aligned `base` vs `head` speed curves, time-delta curve ($\Delta t(s)$), and G-G diagram.
2. **DAG & Provenance Explorer:** Interactive stage graph (`geometry -> aero -> aero_map -> lap_sim`) displaying Cache Hit vs Recomputed badges, BLAKE3 hashes, solver digests, and timings.
3. **Branch & Snapshot Timeline:** Clean DAG history with tag filters, gate status badges, and 1-click diff selection.
4. **Audit & Compute Ledger View:** ATR budget progress bar, hash-chain integrity status, actor breakdown (Human vs CI vs Agent), and live streaming logs during active runs.

---

## 2.6 First-Class MCP Server for LLM Agents (`talos mcp`)

Built with the official Python `mcp` SDK (`python/talos_ci/mcp_server/`), compatible with **Claude Code, Claude Desktop, OpenAI Codex / ChatGPT Agents, Cursor, Antigravity**, and any MCP-compliant host.

**Transports:**
- `talos mcp serve --transport stdio` (default for local coding/engineering agents)
- `talos mcp serve --transport http --host 127.0.0.1 --port 8765` (Streamable HTTP for remote/multi-agent setups)

### Exposed MCP Tools

**Read-Only Inspection & Diagnostics (Always Safe):**
1. `talos_repo_status()` — active branch, `HEAD`, dirty files, active CAD locks, offline mode status.
2. `talos_list_snapshots(branch?, limit?)` — snapshot history with gate summaries, actor types, and tags.
3. `talos_diff_snapshots(base_ref, head_ref)` — structured engineering diff JSON: YAML param changes, 3D geometry bbox/frontal-area/Hausdorff deltas, aero deltas, multi-circuit lap & sector deltas, and gate pass/fail changes.
4. `talos_trace_lineage(ref, target)` — full backward/forward provenance DAG from any lap time or output artifact back to geometry hash, params, and solver digest.
5. `talos_explain_gate_failure(ref)` — returns failing gate expressions, actual vs expected values, offending track sectors, mesh quality metrics, and solver residual tail.
6. `talos_query_audit_ledger(limit?, actor_type?)` — ATR budget remaining, compute breakdown, and ledger hash-chain verification status.

**Controlled Execution (Branch-Isolated, Budget-Capped, Audited):**
7. `talos_run_pipeline(profile="fast", commit_message?, max_atr_units?)` — executes DAG with cache reuse; fails fast if estimated/actual cost exceeds `budgets.agent_max_atr_units`; records every derivation and audit log entry with `actor_type: "agent"`.
8. `talos_propose_sweep(base_ref, branch_prefix, param_overrides_list, profile="fast")` — automatically creates isolated experiment branch(es), applies parameter variations, runs fast-fidelity DAG, commits results as agent-tagged snapshots, and returns a ranked Pareto comparison table (e.g., Monza vs Monaco lap time & aero balance). **Never mutates `main` directly.**
9. `talos_generate_report(base_ref, head_ref, format="markdown"|"fsae_design")` — produces structured engineering review / FSAE Design Event justification report.

### Exposed MCP Resources & Prompt Templates
- **Resources:** `talos://repo/status`, `talos://dag/current`, `talos://audit/budget`, `talos://snapshots/{id}/summary`
- **Prompts:**
  - `diagnose_lap_regression(base_ref, head_ref, circuit)` — guides the LLM to correlate sector-by-sector speed loss with drag/downforce/balance shifts and exact geometry parameter diffs.
  - `review_aero_branch(base_ref, head_ref)` — structured engineering PR review with gate verification and trade-off analysis.
  - `prepare_fsae_design_defense(base_ref, head_ref)` — generates Q&A talking points grounded in real convergence & lap-sim provenance for Formula Student judges.

### Mandatory Agent Safety Guardrails
- **Branch protection:** MCP tools are strictly forbidden from committing/merging onto protected branches (`main`).
- **Hard budget cap:** Separate `agent_max_atr_units` ceiling prevents runaway agent compute loops.
- **Full attribution:** Every snapshot, derivation, and audit event initiated via MCP records `actor: { type: "agent", client: "<host>" }`.
- **Immutable ledger:** No MCP tool can edit, truncate, or disable the audit ledger.

---

# 3. Monorepo Structure

```
talosci/
├── Cargo.toml                         # Rust workspace root
├── pyproject.toml                     # Python uv workspace root
├── LICENSE                            # AGPL-3.0-only
├── README.md
├── CONTEXT.md                         # Session handoff & strategic context
├── PLAN.md                            # This master architecture plan
├── .github/workflows/ci.yml           # Rust + Python + Web tests & golden benchmarks
│
├── crates/
│   ├── talos-core/                    # PART 1: FastCDC + BLAKE3 CAS, object store, SQLite index,
│   │   ├── Cargo.toml                 #         checkout/hydration, locks, lineage, 3D STL geom diff
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── cas/                   # FastCDC chunker, Zstd codec, atomic chunk store, Layout objects
│   │       ├── mesh/                  # mesh-cells-v1 codec (see MESH_CODEC_PLAN.md)
│   │       ├── objects/               # Artifact, Tree, Derivation, Snapshot, Ref, Lock schemas
│   │       ├── index/                 # SQLite WAL index & fast-path stat scanner
│   │       ├── repo/                  # init, add, commit, branch, checkout, merge, diff, gc
│   │       ├── geom/                  # Rust STL parser, bbox/area/watertightness, Hausdorff diff
│   │       ├── audit/                 # Hash-chained FIA ATR compute ledger
│   │       └── remote/                # RemoteBackend trait (Local / S3 / R2 / HTTP)
│   ├── talos-lapsim/                  # PART 2: Blazing-fast deterministic Rust QSS lap-time solver
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── track.rs               # Track centerline, curvature, sectors
│   │       ├── vehicle.rs             # Vehicle params, load-sensitive tire model, AeroMap interp
│   │       └── solver.rs              # G-G-V forward/backward integration + trace output
│   └── talos-py/                      # PyO3 native extension exposing talos-core & talos-lapsim to Python
│       ├── Cargo.toml
│       └── src/lib.rs
│
├── python/
│   └── talos_ci/
│       ├── cli/                       # Typer CLI (`talos init/add/commit/diff/run/ui/mcp/audit/report`)
│       ├── pipeline/                  # talos.yaml parser, DAG topo-scheduler, memoization, gate evaluator
│       ├── workers/
│       │   ├── geometry.py            # Parametric multi-element wing + STEP/STL inspector + legality box
│       │   ├── aero_fast.py           # NeuralFoil / VLM fast PR aero solver
│       │   ├── aero_openfoam.py       # Dockerized OpenFOAM adapter + residual & checkMesh gates
│       │   ├── aero_map.py            # Response surface compiler (CL, CD, CoP/balance)
│       │   └── lapsim.py              # Bridge to Rust talos-lapsim + Parquet trace writer
│       ├── report/                    # Markdown PR diff & FSAE Design Event HTML/PDF report builder
│       ├── server/                    # FastAPI REST + WebSocket API serving `talos ui`
│       └── mcp_server/                # Official MCP server (stdio + Streamable HTTP) for LLM agents
│
├── web/                               # React + TypeScript + Vite + Three.js Review & Diff UI
│   ├── package.json
│   └── src/
│       ├── components/Viewport3D.tsx  # Base vs Head 3D overlay + deviation heatmap + legality box
│       ├── components/DagGraph.tsx    # Interactive lineage & cache-hit graph
│       ├── components/LapCharts.tsx   # Synchronized speed, delta-time & G-G plots
│       └── pages/                     # DiffReviewPage, BranchesPage, AuditLedgerPage
│
├── assets/
│   ├── tracks/                        # Built-in F1 (monza, spa, monaco) + FSAE track definitions
│   └── examples/                      # Ready-to-run starter repos (fsae-rear-wing, f1-rear-wing)
│
└── tests/
    ├── benchmarks/                    # Golden-fixture physics parity tests (skidpad, accel, NACA, Ahmed)
    ├── integration/                   # End-to-end VCS + Pipeline + MCP integration tests
    └── fixtures/
```

---

# 4. Phased Weekend Execution Plan

Every phase ends with a **working, testable, commit-worthy milestone** — zero dark multi-month building.

### Phase 0: Toolchain & Workspace Bootstrap *(2 hours)*
- Install Rust toolchain (`rustup`, `rustc`, `cargo`) + `maturin`.
- Initialize Git (for TalosCI's own source code) + GNU AGPLv3 `LICENSE` + Cargo workspace (`talos-core`, `talos-lapsim`, `talos-py`) + `uv` Python project + `web/` Vite/React/TS scaffold.
- Verify `maturin develop` round-trip: Python calls a Rust function in `talos-core`.
- Add GitHub Actions CI running `cargo test` + `pytest`.
- **Exit Criteria:** Green Rust + Python + PyO3 build and passing smoke test in CI.

### Phase 1: Part 1 — Talos VCS Core *(Weekends 1–2)*
- Implement `talos-core`:
  - FastCDC chunker + BLAKE3 hashing + Zstd atomic CAS store.
  - Lossless byte-exact mesh codec `mesh-cells-v1` for binary STL (milestones M0–M6 in [`MESH_CODEC_PLAN.md`](./MESH_CODEC_PLAN.md); adds roughly two weekends to this phase).
  - Typed `Artifact` (with automatic `ArtifactKind` detection + Rust STL metadata extraction), `Tree`, `Derivation`, `Snapshot`, `Ref`, `Lock`.
  - SQLite WAL index + fast-path workspace stat scanner.
  - CoW reflink / hardlink checkout + `--lazy` hydration.
  - Typed `talos diff` (structured YAML numeric diff + Rust 3D STL bbox/area/Hausdorff surface diff).
  - Structured YAML merge + explicit binary conflict locking & resolution (`lock`, `unlock`, `resolve`).
  - `talos lineage` backward/forward traversal + `talos gc`.
- Expose via `talos-py` (PyO3) and build the full Part 1 `talos` CLI (`init`, `status`, `add`, `commit`, `log`, `branch`, `checkout`, `diff`, `merge`, `lock`, `lineage`, `gc`).
- **Exit Criteria:** A user can initialize a `.talos/` repo with a real 3D wing STL + `vehicle.yaml`, branch, modify the wing & setup, lock CAD, commit, run `talos diff main exp-wing` and get semantic YAML deltas + exact 3D geometric deviation metrics, switch branches instantaneously with deduplicated chunks, and pass 100% of VCS unit/integration tests (including crash-recovery & deduplication ratio assertions).

### Phase 2: Part 2A — Pipeline Engine, Fast Physics & Rust Lap-Sim *(Weekends 3–4)*
- Implement `talos.yaml` schema, DAG topological scheduler, deterministic `Derivation` memoization cache, and declarative gate evaluator (`fail`/`warn` + `compare_to: main`).
- Implement **Geometry Worker** (parametric multi-element wing generator + STL/STEP watertightness & FIA/FSAE legality box checks).
- Implement **Fast Aero Worker** (NeuralFoil / lifting-line + ground-effect scaling) + **Aero Map Compiler**.
- Implement **`talos-lapsim` in Rust** + ship built-in **F1 (Monza, Spa, Monaco)** and **FSAE (Skidpad, 75m Accel, Autocross, Endurance)** track suites.
- Implement **Golden-Fixture Physics Benchmark Suite** (analytical skidpad/accel parity + NACA 0012/2412 reference polars).
- **Exit Criteria:** Changing `vehicle.yaml` gets 100% cache hit on geometry/aero and finishes lap-sim in < 100ms; changing rear-wing flap AoA in `wing.yaml` invalidates & re-runs the full chain in < 5 seconds, evaluates all gates against `main`, and writes linked `Derivation` provenance records.

### Phase 3: Part 2B — Browser 3D Diff UI + First-Class MCP Server + Live Demo *(Weekend 5)*
- Build FastAPI server (`talos ui`) exposing snapshots, diffs, 3D STL meshes + per-vertex deviation arrays, DAG graphs, and lap traces.
- Build React + TypeScript + Three.js **Snapshot Diff Review UI** (3D Base vs Head overlay + legality box, DAG cache view, multi-circuit lap/sector deltas, speed & delta-time charts).
- Build **`talos mcp` Server** (`stdio` + Streamable HTTP) with all 9 tools, resources, prompts, branch protection, and agent budget caps; verify end-to-end with Claude Code & OpenAI/Codex agent sessions.
- Deploy a **hosted read-only interactive web demo** (e.g., Cloudflare Pages / Vercel) showcasing a real rear-wing upgrade PR diff (Monza vs Monaco trade-off + FSAE Autocross).
- **Exit Criteria:** Full interactive visual diff working locally and publicly online, AND an LLM agent (Claude/Codex) can autonomously inspect a regression, trace its lineage to the exact wing parameter, propose a sweep on an isolated branch, and generate a verified review report.

### Phase 4: Part 2C — Dockerized OpenFOAM, ATR Audit Ledger, FSAE Report & Remote Sync *(Weekends 6–7)*
- Implement **Dockerized OpenFOAM Worker** (`snappyHexMesh` + `checkMesh` quality gate + `simpleFoam` + live residual WebSocket streaming + force extraction).
- Implement **Tamper-Evident Hash-Chained FIA ATR Audit Ledger** (`talos audit verify`, `talos audit summary`, UI ledger view).
- Implement **`talos report --fsae-design`** judge-ready HTML/Markdown evidence pack.
- Implement **Pluggable S3 / Cloudflare R2 / MinIO Remote Sync** (`talos push`, `talos pull`, `talos clone` with chunk deduplication).
- **Exit Criteria:** Full end-to-end Dockerized OpenFOAM wing case runs through TalosCI, logs verified ATR compute receipts to the tamper-evident ledger, pushes deduplicated chunks to MinIO/S3, and exports a clean FSAE Design Event report.

### Phase 5: Open-Source Launch, Student Adoption & F1 Outreach *(Weekend 8)*
- Publish a real **Validation Case Study** (rear-wing AoA & flap-gap study across F1 Monza/Spa/Monaco + FSAE Autocross, including OpenFOAM convergence proof & benchmark parity numbers).
- Onboard **3–5 Formula Student beta teams** (start with SRM alumni network, IIT Madras Raftar / IIT Bombay Racing, and UK FSAE teams like Oxford Brookes / Bath / Loughborough).
- Launch publicly on GitHub, r/F1Technical, r/FSAE, Hacker News, and LinkedIn with a 60-second demo video (showing `talos diff`, 3D overlay, cache hit vs miss, and Claude/Codex running via `talos mcp`).
- Direct engineering-peer outreach to F1 Software Engineering Managers (Williams, Alpine, Red Bull, Mercedes, McLaren, Canopy Simulations, VI-grade, McLaren Applied).

---

# 5. Open-Core Data Ethics & Evolution Strategy (Student $\rightarrow$ Pinnacle Motorsport)

Bake trust into the architecture from Day 1 — never scrape private user geometry:

1. **Tier 1 — Opt-In Anonymized Engine Telemetry (`telemetry: false` by default):**
   - Strictly operational metadata only (mesh cell counts, `checkMesh` / `simpleFoam` divergence error codes, convergence timings, cache hit ratios) — zero geometry or file names. Used to build auto-healing CFD diagnostics.
2. **Tier 2 — Opt-In "Open Commons" Public Repos (Post-Season FSAE Flywheel):**
   - Explicit `talos archive --public --license cc-by-4.0` workflow for graduating FSAE teams & college labs to publish post-season validated cars in exchange for free hosted interactive portfolios, verified Design Event badges, and open leaderboard visibility. Builds a cleanly licensed dataset for training open-weights fast aero pre-screening surrogates.
3. **Tier 3 — Hard Air-Gapped / Zero-Retention Private Mode (`--offline`):**
   - Zero network calls guaranteed. Foundation for paid commercial extensions later (SSO/RBAC, Slurm/K8s HPC dispatch, STAR-CCM+/Fluent/CATIA/NX/ATLAS adapters, FIA ATR compliance sign-off packs).

---

# 6. Anti-Scope-Creep Guardrails (Explicitly Out of Scope for v0.1–v0.4)

To ensure TalosCI ships fast and stays sharp, **do NOT build** any of the following before Phase 5 ships publicly:
- No browser CAD / B-Rep geometry modeling kernel (consume STEP/STL + parametric YAML generators).
- No proprietary CFD/FEA Navier-Stokes solver from scratch (wrap NeuralFoil/VLM + Dockerized OpenFOAM cleanly).
- No fake 3-way binary CAD file merging (use locks + 3D visual diff + explicit resolution).
- No live 1000Hz trackside telemetry database / Nominal-style rig streamer (defer to v1.0+ as a `telemetry_correlate` DAG plugin).
- Launch includes the self-hosted Workbench defined in [`WORKBENCH_PLAN.md`](./WORKBENCH_PLAN.md).
  It opens without login by default. Accounts, project roles, and per-user ATR accounting are
  available when explicitly enabled. SaaS billing, organisations, and multi-node/cloud
  scheduling are out of scope.
