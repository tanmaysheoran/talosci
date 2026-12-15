<div align="center">
  <img src="site/favicon.svg" alt="TalosCI" width="56" height="56" />
  <h1>TalosCI</h1>
  <p><strong>Open-source Engineering Version Control System &amp; Simulation CI/CD Platform for Motorsport</strong></p>
  <p>
    Track binary STL &amp; STEP assemblies · Run cached OpenFOAM CFD &amp; 2.7 ms Rust lap simulations · Gate every branch with 3D Hausdorff diffs &amp; FIA ATR compute ledgers
  </p>
  <p>
    <a href="https://github.com/tanmaysheoran/talosci/actions/workflows/ci.yml"><img src="https://github.com/tanmaysheoran/talosci/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
    <a href="./LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-0f1f10?labelColor=162a17&color=2e6b34" alt="Apache 2.0 License" /></a>
    <img src="https://img.shields.io/badge/core-Rust%20%2B%20Python%203.13%20%2B%20React-162a17" alt="Rust + Python + React" />
    <img src="https://img.shields.io/badge/CFD-OpenFOAM%202406%20%2B%20Slurm-162a17" alt="OpenFOAM 2406 + Slurm" />
  </p>
  <p>
    <a href="https://talosci.com">talosci.com</a> ·
    <a href="#workbench-walkthrough">UI Walkthrough</a> ·
    <a href="#quick-start">Quick Start</a> ·
    <a href="#architecture">Architecture</a> ·
    <a href="#distributed-compute--slurm-hpc">Remote Workers &amp; Slurm</a> ·
    <a href="#cli-reference">CLI Reference</a> ·
    <a href="./docs/DEPLOYMENT.md">Production Guide</a>
  </p>
</div>

<br />

<p align="center">
  <img src="docs/media/shot-compare.jpg" alt="TalosCI Branch Comparison showing lap delta, aero CL/CD metrics, 3D Hausdorff surface heatmap, and passing regression gates" width="100%" />
</p>

> **Git tracks lines of text.** TalosCI tracks 3D CAD meshes, multi-fidelity aerodynamics, vehicle setups, and lap times in one hash-verified graph — built from scratch in Rust + Python + Three.js for Formula Student / FSAE teams, university aero labs, GT3/WEC groups, and motorsport engineers.

---

## Workbench Walkthrough

Explore the showcase website in [`site/index.html`](./site/index.html) (hosted at [talosci.com](https://talosci.com)) or watch the recorded 1280×720 walkthrough captures directly:

- **[Walkthrough 1 — 3D CAD Analysis, Branch Compare &amp; Synchronized Lap Replay](./docs/media/walkthrough-review.webm)** (`walkthrough-review.webm`)
- **[Walkthrough 2 — Pull Requests with 3D Pins, Actions Pipeline DAG &amp; Storage GC](./docs/media/walkthrough-workflow.webm)** (`walkthrough-workflow.webm`)

<table>
  <tr>
    <td width="50%">
      <img src="docs/media/shot-model3d.jpg" alt="3D STL and STEP Model Analysis with FSAE 2026 Legality Envelope" />
      <br />
      <strong>3D CAD &amp; Legality Envelope</strong> — Native binary/ASCII STL and OpenCASCADE STEP/IGES inspection, assembly part trees, watertight checks, and custom regulation keep-out overlays.
    </td>
    <td width="50%">
      <img src="docs/media/shot-models-diff.jpg" alt="Side-by-side 3D model comparison between main and feat/high-df" />
      <br />
      <strong>Dual 3D Model Compare</strong> — Synchronized Side-by-Side, Swipe, Onion-Skin, and Rust Cell-BVH Hausdorff deviation modes across any two branches or commits.
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="docs/media/shot-replay.jpg" alt="Two-branch synchronized lap replay with track map, speed trace, and G-G envelope" />
      <br />
      <strong>Synchronized Lap Replay</strong> — Play two branches head-to-head on built-in F1/FSAE circuits or imported GPS, XY, MoTeC CSV, and GPX tracks with live delta &amp; G-G traces.
    </td>
    <td width="50%">
      <img src="docs/media/shot-pr.jpg" alt="Pull Request #1 with 3D surface pin comment, CI gates, and merge readiness" />
      <br />
      <strong>Pull Requests &amp; 3D Surface Pins</strong> — Shift+click any CAD surface to pin review comments in `(X, Y, Z mm)`, enforce auto-CI merge gates, lock STEP files, and notify Discord/Slack.
    </td>
  </tr>
</table>

---

## Why TalosCI

| Capability | Git + LFS + DVC + Custom Scripts | TalosCI |
| --- | --- | --- |
| **3D CAD binary storage** | Whole-file re-uploads on triangle re-order | **`mesh-cells-v1` spatial codec** (order/rotation invariant, ~94% chunk reuse on local edits) + cached **STEP/IGES** tessellation |
| **Engineering diffs** | Line-based text diffs; opaque binaries | Semantic **YAML `%` diffs** + **3D Hausdorff deviation heatmaps** + **lap-time delta traces** |
| **Simulation caching** | External CI caches, manual invalidation | Content-addressed **Derivation DAG** with selective `#section` YAML cache keys |
| **CFD &amp; Lap-Sim execution** | Ad-hoc SSH scripts &amp; untracked folders | Hardened **Docker OpenFOAM 2406 MPI** + **Slurm HPC workers** + **2.7 ms Rust QSS lap-sim** |
| **Live CFD telemetry** | `tail -f log.simpleFoam` over SSH | Live WebSocket **log-scale residual &amp; `Cl`/`Cd` charts** + **3D `Cp`/`p`/`|U|`/`wss` + wake slice viewer** |
| **Provenance &amp; ATR audit** | None | Tamper-evident **BLAKE3 hash-chained SQLite ledger** (`talos audit verify`) + FSAE HTML/PDF design packs |
| **AI agent guardrails** | Unconstrained shell access | First-class **MCP server (`talos mcp`)** with protected-branch blocks &amp; hard ATR compute budgets |

---

## Architecture

```mermaid
flowchart LR
    A["CAD (STL / STEP) + YAML + Tracks"] --> B["Talos VCS (Rust)<br/>FastCDC · mesh-cells-v1 · BLAKE3<br/>SQLite WAL · Locks · CAS GC"]
    B --> C["Simulation DAG (talos.yaml)<br/>#section Cache Keys · Gates"]
    C --> D1["Geometry<br/>Parametric Wing &amp; Keepouts"]
    C --> D2["Aero Solvers<br/>NeuralFoil · OpenFOAM 2406 MPI<br/>Docker / Slurm Workers"]
    C --> D3["Rust Lap-Sim<br/>2.7 ms/lap · F1/FSAE &amp; GPX/CSV"]
    D1 & D2 & D3 --> E["Provenance &amp; Audit<br/>Derivation DAG · BLAKE3 ATR Ledger"]
    E --> F["Workbench UI · Pull Requests<br/>3D Fields · Webhooks · MCP Server"]
```

### Core Layers

1. **Talos VCS (`crates/talos-core`):** Standalone Rust VCS (not wrapping Git or DVC) featuring FastCDC + BLAKE3 + Zstd-3 CAS storage, lossless byte-exact **`mesh-cells-v1`** STL storage ([spec](./docs/spec/mesh-cells-v1.md)), Cell-BVH Hausdorff diffs, binary CAD locking, open-PR-safe garbage collection (`talos gc` &amp; Settings UI), and S3/R2/HTTP CAS remote sync.
2. **Native CAD &amp; Physics Workers (`python/talos_ci/workers`, `crates/talos-lapsim`):**
   - **CAD &amp; Rules:** OpenCASCADE STEP/IGES tessellation &amp; assembly parts (`cascadio` + `trimesh`), watertightness/unit diagnostics, and custom `talos.yaml` `project.regulations` bounding boxes, keep-out zones, ground clearance, and frontal area caps.
   - **OpenFOAM 2406 CFD:** Hardened `snappyHexMesh` + `simpleFoam` (`k-ω SST`) with MPI parallelism (`mpirun`), `coarse`/`medium`/`fine` presets, `half_car_y0` symmetry, moving ground, rotating wheels, live residual/`Cl`/`Cd` charts, and 3D `Cp`/`p`/`|U|`/`wss` + wake slice rendering.
   - **Rust Lap-Sim (`talos-lapsim`):** Quasi-steady-state G-G-V lap simulator (`~2.7 ms/circuit`) with built-in MIT-licensed GPS F1 (`monza`, `spa`, `monaco`) &amp; Formula Student SLAM circuits plus instant browser preview and GPS/XY/MoTeC CSV &amp; GPX track import.
3. **Team Collaboration &amp; Production Ops (`python/talos_ci/server`, `web/`):**
   - **Pull Requests:** Review approvals, 3D-pinned CAD comments, auto-CI merge gates, inline CAD lock badges, and SSRF-checked Discord, Slack, and HMAC-SHA256 webhooks.
   - **Auth &amp; Security:** Generic OIDC Discovery (PKCE + JWKS RS256/ES256 + domain allowlists), GitHub OAuth2 (org allowlists), per-repo RBAC, sliding-window rate limiting, and Caddy TLS Compose stack ([`deploy/compose.prod.yaml`](./deploy/compose.prod.yaml)).
   - **Guarded MCP Server (`talos mcp serve`):** 9 engineering tools over `stdio` or Streamable HTTP with protected-branch enforcement and hard `budgets.agent_max_atr_units` caps.

---

## Quick Start

### 1. Build from Source (Rust + Python 3.13 + Web)

```bash
# Install Python dependencies
uv sync --dev --no-install-project --python 3.13

# Build the Rust/PyO3 native extension (talos-core + talos-lapsim)
uv run --python 3.13 maturin develop --release --uv --manifest-path crates/talos-py/Cargo.toml

# Build the React + TypeScript + Three.js workbench
npm --prefix web install && npm --prefix web run build
```

> Optional extras: install `uv pip install -e ".[cad,sso]"` (or `cascadio trimesh PyJWT[crypto]`) for native STEP/IGES tessellation and OIDC/GitHub SSO.

### 2. Run a Full FSAE or F1 Wing Workflow in 10 Seconds

```bash
# Seed a starter repo ('fsae-rear-wing' or 'f1-rear-wing')
talos init ./my-wing --example fsae-rear-wing
cd my-wing

# Execute the 4-stage DAG (geometry -> aero -> aero_map -> lap_sim) and commit baseline
talos run --profile fast --commit "baseline: rear wing"

# Branch, adjust flap AoA in params/wing.yaml, re-run & compare against main
talos branch feat/high-df && talos checkout feat/high-df
talos run --profile fast --commit "feat: high-downforce flap"

# Semantic YAML % diff + Rust 3D STL Hausdorff surface deviation
talos diff main feat/high-df --heatmap

# Verify tamper-evident FIA ATR audit chain & export judge-ready FSAE Design Pack
talos audit verify
talos report main feat/high-df --fsae-design --html --out fsae-design-pack.html

# Launch the local browser workbench
talos ui --open
```

### 3. Self-Host the Team Workbench (with Real Docker OpenFOAM)

```bash
docker pull opencfd/openfoam-default:2406
talos serve --data ./talos-data --host 0.0.0.0 --port 8080 --allow-docker-workers
```

For multi-user accounts, OIDC/GitHub SSO, and automatic HTTPS with Caddy, see [`docs/DEPLOYMENT.md`](./docs/DEPLOYMENT.md) and [`deploy/compose.prod.yaml`](./deploy/compose.prod.yaml).

> **Security note:** `--allow-docker-workers` (or `deploy/compose.docker-workers.yaml`) grants Docker container execution on the host — use only on trusted team servers or offload CFD to isolated remote workers below.

---

## Distributed Compute &amp; Slurm HPC

Host the lightweight web UI on a cheap VPS (`--worker-mode remote` or `hybrid`) and connect lab workstations or university HPC clusters over outbound HTTPS (no inbound firewall ports required):

```bash
# Lab workstation with Docker OpenFOAM 2406
talos worker start \
  --server https://talos.yourteam.edu \
  --worker-secret "$TALOS_WORKER_SECRET" \
  --name lab-aero-box --executor docker --cpus 16 --memory-gb 64

# University Slurm cluster (login node with Apptainer / Singularity / module load)
talos worker start \
  --server https://talos.yourteam.edu \
  --worker-secret "$TALOS_WORKER_SECRET" \
  --name hpc-slurm --executor slurm \
  --slurm-partition aero --slurm-runtime apptainer --cpus 32 --memory-gb 128
```

---

## Connecting AI Agents (`talos mcp`)

Connect **Claude Code**, **Cursor**, or **Codex** over MCP `stdio`:

```json
{
  "mcpServers": {
    "talos": {
      "command": "talos",
      "args": ["mcp", "serve", "--transport", "stdio", "--repo", "/path/to/your/talos-repo"]
    }
  }
}
```

Agents can diff snapshots (`talos_diff_snapshots`), explain gate failures (`talos_explain_gate_failure`), trace provenance (`talos_trace_lineage`), run budget-capped multi-branch sweeps (`talos_propose_sweep`), and generate FSAE reports — while hard guardrails block direct commits to `main` and enforce `budgets.agent_max_atr_units`.

---

## CLI Reference

| Command | Purpose |
| --- | --- |
| `talos init [--example fsae-rear-wing\|f1-rear-wing] [--offline]` | Initialize a standalone `.talos/` engineering repository |
| `talos add <paths> [--lazy]` / `talos commit -m "..."` | Chunk/encode (`mesh-cells-v1` / FastCDC), stage &amp; commit an immutable `Snapshot` |
| `talos diff <base> <head> [--heatmap] [--json]` | Semantic YAML `%` diff + Rust 3D STL Hausdorff deviation &amp; chunk reuse |
| `talos run [--profile fast\|cfd] [--commit "..."]` | Execute the `talos.yaml` DAG with Derivation memoization &amp; regression gates |
| `talos lineage <artifact_or_hash>` | Trace backward &amp; forward provenance across the Derivation DAG |
| `talos audit verify` / `talos audit summary` | Verify BLAKE3 hash-chain integrity &amp; inspect FIA ATR compute attribution |
| `talos report <base> <head> [--fsae-design] [--html]` | Generate Markdown PR review or printable Formula Student HTML/PDF pack |
| `talos remote` / `talos push` / `talos pull` / `talos clone` | Deduplicated CAS sync to local/NFS, S3/R2, or a hosted Talos HTTP server |
| `talos lock` / `talos unlock` / `talos gc` | Explicit binary CAD locking and open-PR-safe CAS garbage collection |
| `talos ui` / `talos serve --data DIR [--accounts] [--allow-docker-workers]` | Launch local or self-hosted GitHub-style workbench, API &amp; SSO server |
| `talos worker start --server URL [--executor docker\|slurm]` | Connect a lab workstation or university Slurm cluster to the worker pool |
| `talos mcp serve [--transport stdio\|http]` | Run the guarded MCP server for AI engineering agents |

---

## Documentation, Specs &amp; License

- **Project Showcase Website:** [`site/`](./site/index.html)
- **Production Deployment, SSO &amp; Backups:** [`docs/DEPLOYMENT.md`](./docs/DEPLOYMENT.md) · [`deploy/compose.prod.yaml`](./deploy/compose.prod.yaml) · [`scripts/backup-talos.sh`](./scripts/backup-talos.sh)
- **Validation Benchmarks &amp; Case Study:** [`docs/validation-case-study.md`](./docs/validation-case-study.md)
- **Spatial Mesh Codec Specification:** [`docs/spec/mesh-cells-v1.md`](./docs/spec/mesh-cells-v1.md)
- **Architecture Plans &amp; Plugin Example:** [`docs/plans/`](./docs/plans/) · [`examples/workbench-plugin/`](./examples/workbench-plugin/)
- **Track Attributions (MIT):** [`assets/tracks/ATTRIBUTION.md`](./assets/tracks/ATTRIBUTION.md)
- **License:** [Apache License 2.0](./LICENSE)
