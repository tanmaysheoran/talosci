# TalosCI (`talosci`)

Apache 2.0 open-source **Engineering Version Control System (`Talos VCS`) + Simulation CI/CD Platform (`Talos CI`)** built natively for motorsport — from Formula Student / FSAE teams to GT3, WEC, and F1 aero groups.

Git tracks code lines. **TalosCI tracks 3D CAD meshes, multi-fidelity aerodynamics, vehicle setups, and lap times** — with cryptographic provenance, content-addressed simulation caching, interactive 3D WebGL geometry diffs, tamper-evident FIA ATR compute accounting, and a guarded MCP server for AI engineering agents.

---

## Architecture

- **Part 1 — Talos VCS (`crates/talos-core`):**
  - FastCDC + BLAKE3 (pre-compression) + Zstd-3 atomic CAS chunk store.
  - Lossless byte-exact spatial mesh codec **`mesh-cells-v1`** for binary STL ([spec](./docs/spec/mesh-cells-v1.md)): order/rotation invariant `GEOM` cells, Cell-BVH Hausdorff surface deviation diffs, and on-the-fly reduced-resolution WebGL preview decoding directly from `GEOM` cells (zero duplicate cache).
  - Typed engineering object model (`Artifact`, `Tree`, `Derivation`, `Snapshot`, `Layout`, `LockRecord`) backed by SQLite WAL.
  - Lazy hydration (`--lazy`, `talos hydrate`), structured YAML numeric `%` diff & 3-way merge, explicit binary CAD locking, immediate mark-and-sweep `talos gc`, and pluggable CAS remote sync (`LocalFsRemote` + AWS SigV4 S3 / Cloudflare R2 / MinIO).
- **Part 2 — Talos CI (`crates/talos-lapsim`, `python/talos_ci`, `web/`):**
  - Declarative `talos.yaml` simulation DAG with Kahn topo-sort, `#section` YAML selective cache keys, and safe AST-based regression gates (`fail`/`warn` + `compare_to: main`, zero `eval()`).
  - **Physics workers:** Parametric watertight multi-element wing generator + FIA/FSAE legality box checker (`geometry`), fast **NeuralFoil** + 3D Prandtl/Hoerner/slot/ground-effect aero (`aero_fast`), Dockerized **OpenFOAM `simpleFoam`** k-ω SST adapter with `checkMesh` & residual gates (`aero_openfoam`), full-car `AeroMap` compiler, and pure-Rust QSS G-G-V lap-time simulator **`talos-lapsim`** (`~2.7 ms/circuit`) with real MIT-licensed GPS F1 (`monza`, `spa`, `monaco`) & Formula Student SLAM (`fsae_autocross`, `fsae_endurance`, `fsae_skidpad`, `fsae_accel_75m`) tracks.
  - **Tamper-Evident FIA ATR Audit Ledger:** BLAKE3 hash-chained SQLite ledger (`.talos/audit/ledger.sqlite`) with `talos audit verify` & `talos audit summary`.
  - **Browser Workbench (`talos ui`, `talos serve`):** Switch projects, browse immutable snapshots, edit YAML and text, and compare meshes, simulation DAGs, and compute receipts. Dock tabs side by side, share a workspace URL, or replay two stored laps on the same clock. The GitHub Pages demo opens directly in Replay.
  - **First-Class Guarded MCP Server (`talos mcp serve`):** 9 engineering tools, 4 resources, 3 prompts (`stdio` & Streamable HTTP), enforcing protected-branch commit blocking (`main`) and hard `budgets.agent_max_atr_units` caps.

---

## Quick Start

### 1. Build from Source (Rust + Python 3.13 + Web)

```bash
# 1. Install Python dependencies (Python 3.13)
uv sync --dev --no-install-project --python 3.13

# 2. Build the Rust/PyO3 native extension (talos-core + talos-lapsim)
uv run --python 3.13 maturin develop --release --uv --manifest-path crates/talos-py/Cargo.toml

# 3. Build the React + TypeScript + Three.js review UI
npm --prefix web install && npm --prefix web run build
```

### 2. Run a Full FSAE or F1 Wing Simulation Workflow in 10 Seconds

```bash
# Seed a starter repo (choose 'fsae-rear-wing' or 'f1-rear-wing')
talos init ./my-wing --example f1-rear-wing
cd my-wing

# Run the 4-stage DAG (geometry -> aero -> aero_map -> lap_sim) and commit baseline
talos run --profile fast --commit "baseline: rear wing"

# Branch, increase rear flap AoA, re-run & compare against main
talos branch feat/high-df
talos checkout feat/high-df
# (edit params/wing.yaml flap.aoa_deg)
talos run --profile fast --commit "feat: high-downforce flap"

# Semantic YAML % diff + Rust 3D STL Hausdorff deviation
talos diff main feat/high-df

# Verify tamper-evident ATR audit hash chain
talos audit verify

# Export judge-ready Formula Student HTML/PDF evidence pack
talos report main feat/high-df --fsae-design --html --out fsae-design-pack.html

# Launch the workbench with the current repo open
talos ui --open
```

### 3. Run the Workbench on Your Own Server

```bash
docker compose up --build -d
# Or, from a source checkout with the frontend built:
talos serve --data ./talos-data
```

Open `http://127.0.0.1:8080` and create a project from a starter template. The template
creates the first snapshot, so its files are ready to browse. No login is required.
Anyone who can reach a standalone instance can edit its projects and start runs.

In the browser, use **Branches** to create a branch from `main`. Open `params/wing.yaml` from
**Files**, edit `flap.aoa_deg`, and commit to your branch. In **Simulation DAG**, select
**Commit run outputs** and run the fast profile. Compare against `main` in **Diff & Review**
or **Replay**, then merge the branch from **Branches**.

Hosted runs use isolated workspaces. OpenFOAM's Docker-backed solve runs locally; hosted
OpenFOAM stages support dry runs.
Browser commits advance the selected branch; they leave the local working tree untouched.

For a deployment that needs user access controls or HTTP sync, opt in with
`talos serve --accounts --data ./talos-data` or `TALOS_ACCOUNTS=true docker compose up -d`.
Create the first admin with `talos server user add maintainer --admin --data ./talos-data`
(or `docker compose run --rm talos server user add maintainer --admin`).
The **Account** tab manages project roles and ATR quotas. Sign in with `talos login URL`
before pushing to or cloning from `URL/my-wing`.

---

## CLI Command Reference

| Command | Purpose |
| --- | --- |
| `talos init [--example fsae-rear-wing\|f1-rear-wing] [--offline]` | Initialize a standalone `.talos/` engineering repo |
| `talos add <paths> [--lazy]` / `talos commit -m "..."` | Chunk/encode (`mesh-cells-v1` / FastCDC), stage & commit immutable `Snapshot` |
| `talos diff <base> <head> [--heatmap] [--json]` | Semantic YAML `%` diff + Rust 3D STL Hausdorff deviation & cell reuse |
| `talos run [--profile fast\|cfd] [--commit "..."]` | Execute `talos.yaml` DAG with `Derivation` memoization & regression gates |
| `talos lineage <artifact_or_hash>` | Trace full backward & forward provenance across the Derivation DAG |
| `talos audit verify` / `talos audit summary` | Verify BLAKE3 hash-chain integrity & inspect ATR compute attribution |
| `talos report <base> <head> [--fsae-design] [--html]` | Generate Markdown PR review or printable Formula Student HTML/PDF pack |
| `talos remote add\|list\|remove` / `talos push` / `talos pull` / `talos clone` | Deduplicated CAS sync to local/NFS, S3-compatible storage, or a Talos HTTP server |
| `talos mesh inspect\|canonicalize\|verify\|preview\|bench` | Inspect, verify, decimate, or benchmark `mesh-cells-v1` STLs |
| `talos ui [--repo PATH] [--open]` | Launch the local workbench and open projects by path |
| `talos serve --data DIR [--accounts]` | Run the hosted workbench, optionally requiring login |
| `talos login URL` | Authenticate the CLI to an account-enabled server |
| `talos mcp serve [--transport stdio\|http]` | Launch first-class MCP server for Claude Code, Cursor, or Codex agents |

---

## Connecting AI Agents (`talos mcp`)

Add TalosCI to **Claude Code**, **Cursor**, or **Codex** via MCP `stdio`:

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

AI agents can inspect diffs (`talos_diff_snapshots`), diagnose failing gates (`talos_explain_gate_failure`), trace lineage (`talos_trace_lineage`), run bounded multi-branch parameter sweeps (`talos_propose_sweep`), and generate reports (`talos_generate_report`) — while **hard guardrails block commits to protected branches (`main`) and cap ATR spend at `budgets.agent_max_atr_units`**.

After `talos login`, use `talos mcp serve --server-repo https://talos.example.com/my-wing`
for hosted review and pipeline tools. Hosted runs are attributed to the token owner.
Multi-candidate sweeps use a local checkout.

---

## Validation & Licensing

- **Workbench design and scope:** [`WORKBENCH_PLAN.md`](./WORKBENCH_PLAN.md) and the [example viewer and worker plugin](./examples/workbench-plugin/).

- **Validation benchmarks & case study:** [`docs/validation-case-study.md`](./docs/validation-case-study.md)
- **Spatial mesh codec specification:** [`docs/spec/mesh-cells-v1.md`](./docs/spec/mesh-cells-v1.md)
- **Track dataset attributions (MIT):** [`assets/tracks/ATTRIBUTION.md`](./assets/tracks/ATTRIBUTION.md)
- **License:** [Apache License 2.0](./LICENSE)
