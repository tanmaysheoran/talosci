<div align="center">
  <img src="site/favicon.svg" alt="TalosCI" width="56" height="56" />
  <h1>TalosCI</h1>
  <p><strong>Version control for engineering models</strong></p>
  <p>
    Track CAD, meshes, and engineering inputs · Compare revisions · Restore committed files byte for byte
  </p>
  <p>
    <a href="https://github.com/tanmaysheoran/talosci/actions/workflows/ci.yml"><img src="https://github.com/tanmaysheoran/talosci/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
    <a href="./LICENSE"><img src="https://img.shields.io/badge/license-LGPLv3-0f1f10?labelColor=162a17&color=2e6b34" alt="GNU LGPLv3 only" /></a>
    <img src="https://img.shields.io/badge/core-Rust%20%2B%20Python-162a17" alt="Rust + Python" />
    <img src="https://img.shields.io/badge/plugins-Motorsport%20%C2%B7%20OpenFOAM%20%C2%B7%20LapSim-162a17" alt="Plugins: Motorsport, OpenFOAM, LapSim" />
  </p>
  <p>
    <a href="https://talosci.com">talosci.com</a> ·
    <a href="https://docs.talosci.com">docs.talosci.com</a> ·
    <a href="#workbench-walkthrough">UI Walkthrough</a> ·
    <a href="#quick-start">Quick Start</a> ·
    <a href="#supported-file-formats">File Formats</a> ·
    <a href="#architecture">Architecture</a> ·
    <a href="#distributed-compute--slurm-hpc">Remote Workers &amp; Slurm</a> ·
    <a href="#cli-reference">CLI Reference</a> ·
    <a href="./docs/DEPLOYMENT.md">Production Guide</a> ·
    <a href="mailto:hello@talosci.com">hello@talosci.com</a>
  </p>
</div>

<br />

<p align="center">
  <img src="docs/media/shot-compare.jpg" alt="TalosCI Branch Comparison showing lap delta, aero CL/CD metrics, 3D Hausdorff surface heatmap, and passing regression gates" width="100%" />
</p>

TalosCI is a standalone Rust VCS for engineering files, with deduplicated
storage, geometry-aware diffs, and exact restoration of committed file
contents. Install it on its own or add simulation pipelines and the team
Workbench. Solvers are separate plugins, so you install only the ones you use.
With the motorsport plugins, a Formula Student team can version a rear wing,
compare aero results, and see the effect on lap time.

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
| **CFD &amp; Lap-Sim execution** | Ad-hoc SSH scripts &amp; untracked folders | Hardened **Docker OpenFOAM 2406 MPI** + **Slurm HPC workers** + **2.7 ms Rust QSS lap-sim**, each as an optional plugin |
| **Live CFD telemetry** | `tail -f log.simpleFoam` over SSH | Live WebSocket **log-scale residual &amp; `Cl`/`Cd` charts** + **3D `Cp`/`p`/`|U|`/`wss` + wake slice viewer** |
| **Provenance &amp; ATR audit** | None | Tamper-evident **BLAKE3 hash-chained SQLite ledger** (`talos audit verify`) + FSAE HTML/PDF design packs |
| **AI agent guardrails** | Unconstrained shell access | First-class **MCP server (`talos mcp`)** with protected-branch blocks &amp; hard ATR compute budgets |

---

## Architecture

Start at the [architecture registry](docs/ARCHITECTURE.yaml) to find the owner, tests and safety rules for a change.
Motorsport, LapSim and OpenFOAM each keep the same registry and checker in their own repository.
The [contributor guide](docs-site/src/content/docs/development/architecture.md#checking-the-architecture-map) explains how to verify and refresh them.

```mermaid
flowchart LR
    A["CAD (STL / STEP) + YAML + Tracks"] --> B["Talos VCS (Rust)<br/>FastCDC · mesh-cells-v1 · BLAKE3<br/>SQLite WAL · Locks · CAS GC"]
    B --> C["Optional simulation DAG (talos.yaml)<br/>#section Cache Keys · Gates"]
    subgraph P["Plugins"]
        D1["Motorsport<br/>Wing Geometry · Keepouts · NeuralFoil"]
        D2["OpenFOAM 2406 MPI<br/>Docker / Slurm"]
        D3["Rust Lap-Sim<br/>2.7 ms/lap · F1/FSAE &amp; GPX/CSV"]
    end
    C --> D1 & D2 & D3
    D1 & D2 & D3 --> E["Provenance &amp; Audit<br/>Derivation DAG · BLAKE3 ATR Ledger"]
    E --> F["Workbench UI · Pull Requests<br/>3D Fields · Webhooks · MCP Server"]
```

### Core Layers

1. **Talos VCS (`crates/talos-core`):** Standalone Rust VCS (not wrapping Git or DVC) featuring FastCDC + BLAKE3 + Zstd-3 CAS storage, lossless byte-exact **`mesh-cells-v1`** STL storage ([spec](./docs/spec/mesh-cells-v1.md)), Cell-BVH Hausdorff diffs, binary CAD locking, open-PR-safe garbage collection (`talos gc` &amp; Settings UI), and S3/R2/HTTP CAS remote sync.
2. **Pipelines &amp; CAD (`python/talos_ci/pipeline`, `python/talos_ci/workers`):** Cached `talos.yaml` stages, regression gates, Docker/Slurm executors, OpenCASCADE STEP/IGES tessellation &amp; assembly parts (`cascadio` + `trimesh`), and watertightness/unit diagnostics. The host finds stage workers in installed plugins.
3. **Plugins (separate repositories):** Each adds pipeline workers and prebuilt Workbench views. See [Plugins and MCP](./docs-site/src/content/docs/development/plugins-and-mcp.md) to write your own.
   - **Motorsport (`talosci-motorsport`):** Parametric wings, NeuralFoil aero, full-car aero maps, FSAE design reports, starter projects, and custom `talos.yaml` `project.regulations` bounding boxes, keep-out zones, ground clearance, and frontal area caps.
   - **OpenFOAM 2406 CFD (`talosci-openfoam`):** Hardened `snappyHexMesh` + `simpleFoam` (`k-ω SST`) with MPI parallelism (`mpirun`), `coarse`/`medium`/`fine` presets, `half_car_y0` symmetry, moving ground, rotating wheels, live residual/`Cl`/`Cd` charts, and 3D `Cp`/`p`/`|U|`/`wss` + wake slice rendering.
   - **Rust Lap-Sim (`talosci-lapsim`):** Quasi-steady-state G-G-V lap simulator (`~2.7 ms/circuit`) with built-in MIT-licensed GPS F1 (`monza`, `spa`, `monaco`) &amp; Formula Student SLAM circuits plus instant browser preview and GPS/XY/MoTeC CSV &amp; GPX track import.
4. **Team Collaboration &amp; Production Ops (`python/talos_ci/server`, `web/`):**
   - **Pull Requests:** Review approvals, 3D-pinned CAD comments, auto-CI merge gates, inline CAD lock badges, and SSRF-checked Discord, Slack, and HMAC-SHA256 webhooks.
   - **Auth &amp; Security:** Generic OIDC Discovery (PKCE + JWKS RS256/ES256 + domain allowlists), GitHub OAuth2 (org allowlists), per-repo RBAC, sliding-window rate limiting, and Caddy TLS Compose stack ([`deploy/compose.prod.yaml`](./deploy/compose.prod.yaml)).
   - **Guarded MCP Server (`talos mcp serve`):** 9 engineering tools over `stdio` or Streamable HTTP with protected-branch enforcement and hard `budgets.agent_max_atr_units` caps.

---

## Quick Start

The one-line installer follows `main`, which includes the TalosCI 0.3 plugin API.
For the [source setup](#1-install-the-vcs-and-make-a-commit), clone the same branch.

```bash
git clone --branch main https://github.com/tanmaysheoran/talosci.git
cd talosci
```

### Install with one command

On Linux or macOS, with a C compiler:

```bash
curl -fsSL https://talosci.com/install.sh | sh
```

Name any [components](#2-choose-optional-components) you want after `sh -s --`:

```bash
curl -fsSL https://talosci.com/install.sh | sh -s -- server cad
```

The [script](./site/install.sh) builds TalosCI from source in
`~/.local/share/talosci` and links `talos` into `~/.local/bin`. It downloads uv
and Rust into the same folder if you don't have them, and never uses sudo.
`server`, `sso` and `all` also need Node.js 22 or later and npm. Simulation
components need [local plugin packages](#3-build-the-simulation-plugins).

Afterwards, manage the install with `talos`:

```bash
talos install          # list components and show which are installed
talos install cad mcp  # add components, keeping the ones you have
talos update           # get the latest version with the same components
```

To remove components, run the script again and name the ones to keep. Set
`TALOS_REF` to install a specific branch, tag or commit; `talos update` then
follows it.

Once a day, `talos` asks GitHub in the background whether that branch has a new
commit, and tells you after a command if it does. Set `TALOS_NO_UPDATE_CHECK=1`
to turn this off.

The steps below work from a source checkout instead.

### 1. Install the VCS and make a commit

From the repository root, with Rust 1.88 or later and Cargo,
[uv](https://docs.astral.sh/uv/), and Python 3.11 or later (the checkout
defaults to 3.13):

```bash
uv sync --locked --no-dev
talos="$PWD/.venv/bin/talos"
"$talos" init ./my-model
(
  cd my-model
  printf 'length_mm: 100\n' > dimensions.yaml
  "$talos" add dimensions.yaml
  "$talos" commit -m "Record model dimensions"
  "$talos" checkout main
)
```

This installs the VCS, CLI, and remote sync without a browser UI or simulation
solver. From the source checkout, `uv run --no-sync talos` also runs the
installed CLI without changing the selected extras.

### 2. Choose optional components

Every extra includes the base VCS. Pass `--extra` once for each component you
want, or select `all`. Include any extras you want to keep each time you sync.

| Extra | Includes | Adds |
| --- | --- | --- |
| `ci` | VCS | Pipeline runner, gates and generic reports. No solvers |
| `server` | `ci` | Local or hosted Workbench and API |
| `mcp` | `ci` | MCP tools for engineering agents |
| `cad` | VCS | STEP, IGES and uncached FreeCAD BRep tessellation |
| `fluent` | VCS | Fluent HDF5 mesh and field previews. Install alongside `server` on the Workbench host. |
| `sso` | `server` | OIDC token verification for single sign-on |
| `aero` | `ci` | Motorsport plugin: wing geometry, NeuralFoil, examples, design reports |
| `lapsim` | `ci` | Lap simulation plugin and solver |
| `openfoam` | `ci` | OpenFOAM plugin: CFD workers and studies |
| `motorsport` | `aero`, `lapsim`, `openfoam` | Full rear-wing workflow |
| `all` | `motorsport`, `server`, `sso`, `cad`, `fluent`, `mcp` | All optional components |

```bash
uv sync --locked --no-dev --extra server --extra cad
```

### 3. Build the simulation plugins

The [Motorsport](https://github.com/tanmaysheoran/talosci-motorsports),
[LapSim](https://github.com/tanmaysheoran/talosci-lapsim) and
[OpenFOAM](https://github.com/tanmaysheoran/talosci-openfoam) repositories each
own their code, tests and architecture map. Their packages are not on a package
index yet. From the TalosCI 0.3 checkout, clone any missing repositories next
to it and build with uv, Rust, Node.js 22 or later and npm:

```bash
git clone https://github.com/tanmaysheoran/talosci-motorsports.git ../talosci-motorsports
git clone https://github.com/tanmaysheoran/talosci-lapsim.git ../talosci-lapsim
git clone https://github.com/tanmaysheoran/talosci-openfoam.git ../talosci-openfoam
bash scripts/build-plugins.sh
uv sync --locked --no-dev --extra all
```

The Motorsport distribution is `talosci-motorsport`. If you already have a
checkout named `talosci-motorsport`, the builder uses it first. To build only
the CFD plugin, run `bash scripts/build-plugins.sh --only openfoam` and sync
with `--extra openfoam`.

The packages go to [`wheels/`](./wheels/README.md). To use them with the
installer, pass that directory as an absolute path and select the host revision
you built against:

```bash
TALOS_REF="$(git rev-parse HEAD)" TALOS_PLUGIN_DIR="$PWD/wheels" sh site/install.sh server motorsport
```

Later `talos install` and `talos update` runs reuse those packages. Set it again
to add another plugin or use newer packages. Restart a running Workbench after
adding a plugin. You do not need to rebuild its UI. Plugins run
with the same access as TalosCI, so install only packages you trust.

### 4. Run the Formula Student rear-wing example

```bash
uv sync --locked --no-dev --extra motorsport
talos="$PWD/.venv/bin/talos"
"$talos" init ./my-wing --example fsae-rear-wing
(
  cd my-wing
  # Geometry → aero → aero map → lap simulation
  "$talos" run --profile fast --commit "Baseline rear wing"
  "$talos" branch feat/high-df
  "$talos" checkout feat/high-df
)
```

Edit the flap angle in `my-wing/params/wing.yaml`, then rerun and compare:

```bash
(
  cd my-wing
  "$talos" run --profile fast --commit "High-downforce flap"
  "$talos" diff main feat/high-df --heatmap
  "$talos" audit verify
  "$talos" report main feat/high-df --fsae-design --html --out fsae-design-pack.html
)
```

Use `--example f1-rear-wing` for the F1 starter. The `fast` profile does not
need OpenFOAM. CFD requires OpenFOAM separately, for example through the
OpenFOAM 2406 Docker image or an OpenFOAM installation on a Slurm worker.

### 5. Launch the Workbench

Install the `server` extra. Add `--extra motorsport` for lap replay, CFD studies
and aero metrics. To serve the browser UI from this checkout, build the React
frontend with Node.js and npm first:

```bash
uv sync --locked --no-dev --extra server
npm --prefix web ci
npm --prefix web run build
uv run --no-sync talos ui --open
```

In local mode, open **Projects** and right-click a project.
**Remove from Workbench** forgets the folder, even if you already moved or deleted it.
**Delete project and files** permanently deletes the local folder, including untracked
files and its Talos history. Check the path and type the project name to confirm.
Both actions require a loopback connection. File deletion is available on Linux and macOS.

To host projects with the same extra:

```bash
uv run --no-sync talos serve --data ./talos-data --host 127.0.0.1 --port 8080
```

For multi-user accounts, OIDC/GitHub SSO, and automatic HTTPS with Caddy, see [`docs/DEPLOYMENT.md`](./docs/DEPLOYMENT.md) and [`deploy/compose.prod.yaml`](./deploy/compose.prod.yaml).

> **Security note:** `--allow-docker-workers` (or `deploy/compose.docker-workers.yaml`) grants Docker container execution on the host — use only on trusted team servers or offload CFD to isolated remote workers below.

### 6. Install LapSim on its own

The lap simulator does not need TalosCI. From a `talosci-lapsim` checkout, with
Rust and Cargo available, install it into a separate environment:

```bash
mkdir -p "$HOME/.venvs"
lap_env="$HOME/.venvs/talos-lapsim"
uv venv --python 3.13 "$lap_env"
uv pip install --python "$lap_env/bin/python" ./crates/talos-lapsim-py
"$lap_env/bin/talos-lapsim" circuits
```

See `crates/talos-lapsim-py/README.md` in that checkout for simulation inputs
and the Python API.

---

## Distributed Compute &amp; Slurm HPC

Run the server in `remote` or `hybrid` mode and connect workers over outbound HTTPS. Install the same pipeline plugins on the server and each worker. For a containerized server, [build the image with `TALOS_PLUGINS`](./docs/DEPLOYMENT.md) set to `openfoam` for CFD alone or `motorsport` for the full rear-wing workflow. On each worker, run `talos login https://talos.yourteam.edu` for snapshot transfers and set `TALOS_WORKER_SECRET` for registration.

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

Connect any MCP-compatible client, such as **Cursor** or **Codex**, over MCP `stdio`:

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

Agents can diff snapshots (`talos_diff_snapshots`), explain gate failures (`talos_explain_gate_failure`), trace provenance (`talos_trace_lineage`), run budget-capped multi-branch sweeps (`talos_propose_sweep`), and generate reports — while hard guardrails block direct commits to `main` and enforce `budgets.agent_max_atr_units`.

---

## CLI Reference

Use `talos help` to list commands. `talos help mesh verify` and `talos mesh verify --help` show the same options. See the [CLI reference](https://docs.talosci.com/reference/cli/) for examples.

| Command | Purpose |
| --- | --- |
| `talos init [--example NAME] [--offline]` | Initialize a standalone `.talos/` engineering repository, optionally from a plugin's example |
| `talos install [<component> ...]` / `talos update [--check]` | Manage optional components and updates for an install-script copy |
| `talos config [--global] [KEY [VALUE]]` / `talos config --list` / `talos gpu [--build]` | Choose [CUDA or Vulkan](#gpu-acceleration), check GPU permission and inspect plugins. The build flag only rebuilds embedded CUDA code. |
| `talos mesh inspect TARGET` / `talos mesh verify TARGET` / `talos hydrate [paths...]` | Inspect or verify a stored mesh by path or hash, or restore lazy paths |
| `talos status` / `talos add [-A\|-u\|-p\|--lazy] <paths>` / `talos unstage` | Inspect workspace status, stage whole artifacts or text hunks, and unstage files |
| `talos commit -m "..." [--amend]` / `talos log [REV or A..B] [--author\|--since\|--grep\|--time] [-- <paths>]` | Create or amend immutable snapshots and filter DAG history |
| `talos diff [--staged] [base] [head] [--stat\|--name-only\|--heatmap] [-- <paths>]` | Unified text diffs, exact-content renames, YAML `%` diffs, and 3D STL Hausdorff diffs |
| `talos branch [-m\|-d\|-D\|-a\|-r\|-vv\|--set-upstream-to]` / `talos switch [-c]` / `talos checkout` | Create, rename, track, switch, and safely delete branches |
| `talos merge [--preview\|--accept-auto\|--export-inputs\|--regenerate\|--ff-only\|--no-ff\|--squash\|--abort\|--continue]` / `talos resolve <path> [--region\|--whole-mesh\|--from-dir]` | 3-way text/YAML merge, grouped OpenFOAM `polyMesh` regional review and validation, and explicit binary or manual conflict resolution |
| `talos restore [--source\|--staged]` / `talos reset [--soft\|--mixed\|--hard]` / `talos rm` / `talos mv` | Restore files, move HEAD with recovery backups, and stage removals or moves |
| `talos stash [push\|list\|show\|apply\|pop\|drop\|clear]` / `talos show <rev>[:<path>]` | Save private unfinished work and inspect historical snapshots or artifacts |
| `talos cherry-pick` / `talos revert` / `talos rebase [-i\|--onto\|--rebase-merges]` | Replay, invert, and reorganize branch history with provenance and optional merge preservation |
| `talos worktree add\|list\|remove` / `talos sparse-checkout set\|list\|disable` | Use independent checkouts that share storage, and materialize selected assemblies or studies |
| `talos blame PATH --rev REV` / `talos parameter-history PATH KEY --rev A..B` / `talos grep TEXT [REV]` | Attribute artifact revisions, trace parameter values, and search stored snapshots |
| `talos bisect start\|run\|status\|reset` | Find a regression using a bounded, resumable simulation or command probe |
| `talos reflog [ref] [--all]` / `talos tag [-a -m\|-d\|--list]` | Recover moved or deleted references and manage immutable release tags |
| `talos remote` / `talos fetch [--all\|--prune\|--tags]` / `talos pull [--merge\|--lazy]` / `talos push [-u\|--force-with-lease\|--tags]` / `talos clone` | Safe conditional CAS sync to local/NFS, OpenSSH, S3/R2, or a hosted Talos HTTP server |
| `talos fetch --check-tip origin main [--json]` | Compare a hosted, file or SSH branch tip with local tracking. Run ordinary fetch to verify or repair content. |
| `talos clone --depth N --filter blob:none` / `talos fetch --deepen N` / `talos fetch --unshallow` | Fetch selected history and defer payloads without changing snapshot IDs |
| `talos fsck [--json]` | Check object, layout, and chunk connectivity and integrity without writing to the repository |
| `talos git import <source> <dest>` / `talos git export <dest>` | Convert local Git histories with commit/ref maps and a loss report |
| `talos archive <rev> <tar>` / `talos bundle [create\|verify\|restore]` | Export workspace bytes or carry a verified release and its history offline |
| `talos signature [sign\|verify\|trust\|untrust]` / `talos extension [approve\|revoke]` | Sign releases with OpenSSH keys and configure local validators and merge drivers |
| `talos submodule [pin\|list\|restore]` / `talos patch [export\|apply]` | Restore pinned assemblies and exchange byte-exact text changes |
| `talos lock` / `talos unlock` / `talos gc [--dry-run\|--prune=now]` | Explicit binary CAD locking and retention-aware, open-PR-safe CAS garbage collection |
| `talos run [--profile fast\|cfd] [--commit "..."]` / `talos lineage <hash>` | Execute the `talos.yaml` DAG with Derivation memoization, gates, and provenance |
| `talos audit verify` / `talos audit summary` / `talos report <base> <head>` | Verify BLAKE3 hash-chain integrity, summarize ATR usage, and write review reports. FSAE design packs need `aero` and the report plugin |
| `talos ui` / `talos serve --data DIR [--accounts] [--allow-docker-workers]` | Launch local or self-hosted GitHub-style workbench, API &amp; SSO server |
| `talos worker start --server URL [--executor docker\|slurm\|local]` / `talos mcp serve [--repo PATH]` | Connect compute workers or run MCP locally. Use `--server-repo URL` with stdio for a hosted project |

On Unix, checkout and clone can materialize raw files with holes for zero blocks
when the filesystem supports sparse allocation. File contents and logical sizes
stay the same. For `talos fsck`, set `TMPDIR` outside the repository if needed;
verifying OpenFOAM topology deltas still requires space for the base files,
patch and sibling outputs.

## Supported file formats

TalosCI stores files with **any extension** and restores the original bytes
offline without the design application. The tables below list additional
capabilities. Format matching ignores the case of the extension.

- **Recognized** means TalosCI assigns a file type. A recognized file may have no built-in viewer.
- **Inspection** reads supported metadata from a committed file. Run `talos inspect PATH --rev HEAD --json` for format evidence, units, references and warnings.
- **Linked 3D** displays a static `.glb` export committed alongside the source. [Link the two files by content hash](docs-site/src/content/docs/modelling/models-and-formats.md#link-an-export-or-result) and update the export when the design changes.

### CAD and 3D models

Install `cad` alongside `server` for STEP, IGES and FreeCAD shapes that need
tessellation. Workbench loads large binary STL and tessellated CAD models
progressively. Native design previews use the saved geometry in the selected
snapshot. If only **Embedded image** appears, the file has a usable thumbnail
but no supported interactive surface. You can [link a GLB export](docs-site/src/content/docs/modelling/models-and-formats.md#link-an-export-or-result).

| Format | Extensions | What you can do |
| --- | --- | --- |
| STL | `.stl` | Inspect ASCII and binary STL. Binary STL supports progressive 3D, face colors, geometry diffs and mesh analysis. Workbench can convert ASCII to binary in a new commit. |
| STEP | `.step`, `.stp` | Inspection. Adaptive storage is on by default. With `cad`, view tessellated geometry, parts and supported face colors. |
| STEP Part 21 | `.p21` | Inspect schemas, products, units and references. Adaptive storage is on by default. With `cad`, view tessellated 3D geometry and parts. |
| IGES | `.iges`, `.igs` | View tessellated geometry and parts with `cad`. |
| Autodesk Fusion | `.f3d`, `.f3z` | Inspection, native 3D preview from OGS display meshes with saved body colors, supported ShapeManager BRep and embedded mesh blobs (including Zstd-compressed archives), embedded PNG fallback, and linked 3D override. |
| SOLIDWORKS | `.sldprt`, `.sldasm`, `.slddrw` | Adaptive storage, inspection, native 3D preview from cached display tessellations or Parasolid XT partitions, snapshot-pinned `.sldasm` sibling resolution, PNG/DIB fallback, and linked 3D override. |
| SOLIDWORKS blocks | `.sldblk` | Recognized. |
| FreeCAD | `.FCStd` | Adaptive ZIP storage, inspection, native Z-up 3D preview from cached BRep triangulations and BMS meshes, tessellation of supported analytic BReps with `cad`, and linked 3D override. |
| Blender | `.blend` | Inspection, native Z-up 3D preview for Blender 2.48–5.x (plain, gzip, or Zstd, including parented objects, `CustomData` and Principled BSDF colors), adaptive storage, and linked 3D override. |
| Blender backups | `.blend1`, `.blend2`, … | Inspect and view numbered backup files with the Blender reader. |
| Maya ASCII | `.ma` | Adaptive storage, inspection and direct Y-up display of supported saved meshes, transforms and shader assignments. Embedded scripts never run. |
| Maya binary | `.mb` | Adaptive storage, inspection, native Y-up 3D preview of supported `FOR4` and `FOR8` static meshes and primitives, and linked 3D override for rigs and unsupported history. |
| Wavefront OBJ and Stanford PLY | `.obj`, `.ply` | Preview polygon meshes. |
| Binary glTF | `.glb` | View static glTF 2 geometry, materials and embedded textures. |
| glTF and FBX | `.gltf`, `.fbx` | Recognized. Adaptive storage unpacks compressed arrays in FBX and Base64 buffers in glTF. |
| 3D Manufacturing Format | `.3mf` | Adaptive ZIP storage is available. No built-in 3D preview. |

### CFD, FEA and simulation

| Format | Extensions or filenames | What you can do |
| --- | --- | --- |
| Ansys Mechanical APDL | `.cdb` | Adaptive storage, linked 3D override, and native Z-up exterior preview for 19 solid, shell and plane element families (including degenerate prisms, pyramids and tets) with automatic grouping above 2,000 elements. |
| Ansys Workbench | `.wbpj`, `.wbpz` | Inspect project files, companion directories and packaged projects. |
| Fluent HDF5 geometry | `.cas.h5`, `.msh.h5` | Inspect cases and meshes. Install `fluent` alongside `server` to view supported geometry. |
| Fluent HDF5 results | `.dat.h5` | Inspect results. With `fluent`, [pair the file with its case or mesh](docs-site/src/content/docs/modelling/models-and-formats.md#link-an-export-or-result) to view fields. |
| Fluent legacy | `.cas`, `.dat`, `.msh`, `.cas.gz`, `.dat.gz`, `.msh.gz` | Inspect supported case, data and mesh records. |
| Gmsh | `.msh` | Inspect mesh metadata. TalosCI distinguishes Gmsh from Fluent by file contents. |
| AFLR3 UGRID | `.b8.ugrid`, `.lb8.ugrid`, `.b4.ugrid`, `.lb4.ugrid`, unambiguous `.ugrid` | Preview the boundary of supported binary volume meshes with 32-bit labels. Optional `ugrid-v1` storage. |
| OpenFOAM `polyMesh` | `points`, `faces`, `owner`, `neighbour`, `boundary` | Stage these five files together for mesh history and merge review. Optional delta storage for compatible binary meshes. |
| CGNS and STAR-CCM+ | `.cgns`, `.ccm`, `.sim` | Recognized. Adaptive storage rearranges arrays of numbers so they compress better. |
| VTK | `.vtk`, `.vtu`, `.vtp`, `.vti`, `.vtr`, `.vts`, `.vtm`, `.pvtu`, `.pvtp`, `.pvti`, `.pvtr`, `.pvts`, `.pvd` | Recognized. Adaptive storage decodes Base64 and rearranges arrays of numbers. |
| HDF5 | `.h5`, `.hdf5` | Adaptive storage unpacks compressed datasets. Field visualization requires a supported Fluent file. |

The Fluent viewer shows **temperature, static pressure and stored velocity
components U, V and W** when present. Choose a frame, phase and cell or face
channel where available. Missing samples stay distinct from zero. Structural
stress, strain and displacement plots are unavailable. See the
[engineering scene limits](docs-site/src/content/docs/modelling/models-and-formats.md#review-a-saved-engineering-scene).

### Data, configuration and other files

| File type | Extensions | What you can do |
| --- | --- | --- |
| Parquet | `.parquet` | Preview up to 200 rows and chart numeric columns. |
| Configuration | `.yaml`, `.yml`, `.json`, `.toml` | Read text and compare revisions. YAML also supports semantic diffs. |
| Track data | `.csv`, `.gpx`, `.json`, `.yaml`, `.yml` | Preview supported files under `tracks/` with the LapSim plugin. |
| Documentation and reports | `.md`, `.markdown`, `.html`, `.pdf` | Render Markdown, read HTML source and download PDF reports. |
| Images | `.png`, `.jpg`, `.jpeg`, `.gif`, `.webp`, `.avif`, `.svg` | Preview images in Workbench. |
| Source and text | `.py`, `.rs`, `.ts`, `.tsx`, `.js`, `.sh`, `.txt`, `.csv` and other UTF-8 text | Browse source and compare text changes. |
| ZIP archives | `.zip` and compatible ZIP-based packages | Adaptive storage unpacks members and reuses unchanged content. |

### Storage codecs and defaults

| Storage option | Eligible files | Default or command to enable |
| --- | --- | --- |
| `raw-cdc` | Any file | Always available as the lossless fallback |
| `mesh-cells-v1` | Binary STL | Enabled by default |
| `ugrid-v1` | Supported binary AFLR3 UGRID | `talos config codec.ugrid true` |
| `polymesh-delta-v1` | Compatible OpenFOAM `polyMesh` revisions | `talos config codec.polymesh_delta true` |
| `adaptive-streams-v1` | STEP | Enabled by default |
| `adaptive-streams-v1` | Every other file, including ZIP packages, SolidWorks, HDF5, VTK, STAR-CCM+, Fluent, FBX and Blender | `talos config codec.adaptive true` |

Enable optional settings **before** staging a revision. With `codec.adaptive true`,
Talos looks for compressed data, Base64 text and arrays of numbers in any file over
64 KiB, and rearranges them so revisions share more. It uses the result only when it
costs less than ordinary chunks, or at most 1% more on a first save. Every file is
rebuilt and checked byte for byte before it is stored.

Savings depend on the format. Unpacked archives can take several times longer to add
and restore, which is why they stay optional. See the
[measurements by file family](research/benchmarks/adaptive_history/README.md#results-by-file-family),
[formats and codecs](docs-site/src/content/docs/reference/formats.md) and
[how adaptive storage works](docs-site/src/content/docs/handbook/raw.mdx).

The study [Unpacking CAD files without losing a byte](https://talosci.com/research/adaptive-streams/)
compares 29 file histories. Read the
[full paper](https://lackofabetter.work/technical-papers/adaptive-streams/) for the method and its limits.

### OpenFOAM mesh storage

To enable **Geometry-aware delta** for OpenFOAM `polyMesh` files, add
`polymesh_delta = true` under `[codec]` in `.talos/config.toml`. Stage all five
mesh files together with `talos add <case>/constant/polyMesh`. Consecutive
revisions reuse verified raw base anchors embedded in flat `polymesh-delta-v1`
layouts without chaining deltas, and `talos add --encoding raw-cdc` creates an
explicit raw checkpoint. Talos uses a delta only when it verifies byte-for-byte
and saves storage; otherwise it uses raw-cdc. Clients need `polymesh-delta-v1`
support to restore or sync these layouts.

### Reviewing an OpenFOAM merge

Run `talos merge --preview` for a paused merge. Use `talos resolve <polyMesh-dir> --region <ID> --ours`
or `--theirs` to resolve disputed edits. Review the new candidate, then run
`talos merge --accept-auto --candidate <ID>`. For a replacement, use
`talos resolve <polyMesh-dir> --from-dir <directory>` or `--manual` for an in-place result.
A change to a bound generation input invalidates the affected approval.

A required external `checkMesh` report currently blocks synthesized and imported
candidates because this build cannot bind that report to the reviewed bytes.
Coupled time or partition changes need a jointly prepared revision. See the
[mesh review configuration](docs-site/src/content/docs/reference/configuration.md#openfoam-polymesh-merge-policy).

### Binary UGRID storage

[Research v5: The cost of cell order](https://talosci.com/research/lossless-ugrid/) ·
[Full paper](https://lackofabetter.work/technical-papers/lossless-ugrid/) ·
[Reproduction guide](./research/README.md) · [CPU and GPU roadmap](./research/ROADMAP.md)

To try lossless AFLR3 storage, set `ugrid = true` in the existing `[codec]`
section of `.talos/config.toml` **before adding** your mesh. Clients reading
these layouts need `ugrid-v1` support. For example:

```bash
talos add case/grid.b8.ugrid
talos mesh inspect case/grid.b8.ugrid
talos mesh verify case/grid.b8.ugrid
talos mesh preview case/grid.b8.ugrid --out boundary.json
```

The codec stores the original binary file, including coordinates, surface
triangles/quads, boundary IDs and tetrahedral, pyramid, prism and hexahedral
connectivity. It supports `.b8.ugrid`, `.lb8.ugrid`, `.b4.ugrid`, `.lb4.ugrid`
and unambiguous `.ugrid` files with 32-bit labels. It shuffles coordinate
**bytes**, without rounding floats, and stores reversible integer differences
for connectivity. The encoder reverses and compares each block before selection.
It uses `raw-cdc` for unsupported inputs, extra sections, ambiguous layouts,
files outside the configured size limits, or when the transform would not
reduce new storage. The boundary preview is a separate visualization; it
never replaces the committed volume mesh.

### GPU acceleration

GPU use is off by default. In **Project settings → Mesh processing**, select
**Use GPU when available**, choose **CUDA** or **Vulkan** under **GPU backend**,
and save. The CLI uses the same settings:

```bash
talos config --global compute.backend cuda   # default if no backend is set
talos config compute.backend vulkan          # override for this project
talos config compute.gpu true                # allow GPU work in this project
talos gpu                                    # inspect effective settings and plugin paths
talos add --gpu wing.stl
talos checkout --no-gpu main
```

| Operation | CUDA | Vulkan |
| --- | --- | --- |
| Binary STL add, mesh codec enabled by default | Optional `TALOS_STL_CUDA` | Optional `TALOS_STL_VULKAN` |
| Binary UGRID add and restore, `talos config codec.ugrid true` | Built on demand | Optional `TALOS_UGRID_VULKAN` |
| OpenFOAM points, quad matching and replay, `talos config codec.polymesh_delta true` | Built on demand | CPU |

[Build the optional plugins](https://docs.talosci.com/handbook/compute/).
They run on the host doing the work. Use absolute paths to trusted libraries
in that process’s environment. On Linux with an NVIDIA driver and CUDA
Toolkit, Talos builds the UGRID and OpenFOAM library with `nvcc` on first use.
`talos gpu --build` rebuilds that library. Vulkan needs a separate build.

`compute.gpu` and `compute.backend` each accept `--global`. A project setting
overrides that user's machine setting. Use `talos config --unset compute.backend`
or `talos config --unset compute.gpu` to inherit again. `add`, `checkout`,
`hydrate` and `mesh verify` accept `--gpu` and `--no-gpu` for one command.
GPU-enabled commands report calls and CPU retries on stderr. Missing plugins,
unsupported stages and declined calls use the CPU. Talos never switches to the
other backend automatically. Stored files remain readable on CPU-only machines.

**Measurements:** [CUDA and Vulkan on 23 STL revisions](https://talosci.com/research/gpu-stl/)
· [Paper and architecture figures](https://lackofabetter.work/technical-papers/gpu-stl/)
· [Reproduce the encoder study](./research/benchmarks/gpu_grouping/README.md)
· [OpenFOAM add and checkout on a T4](https://talosci.com/research/openfoam-cuda/)
· [Reproduce the OpenFOAM study](./research/README.md#reproduce-v6)

### Memory limits

For low-memory runs, `RAYON_NUM_THREADS=4` selects four CPU workers.
Raw chunk reads and writes and UGRID processing use batches of at most four.
Chunk order and final file checks are independent of worker count. To limit
STL metadata processing, set `max_bytes` under `[codec.mesh]`, for example
`134217728` for 128 MiB. Larger STL files still round-trip through raw storage.

---

## Documentation, Specs &amp; License

- **Project Showcase Website:** [`site/`](./site/index.html)
- **Sample Projects with Full Histories:** [`sample/`](./sample/README.md)
- **Production Deployment, SSO &amp; Backups:** [`docs/DEPLOYMENT.md`](./docs/DEPLOYMENT.md) · [`deploy/compose.prod.yaml`](./deploy/compose.prod.yaml) · [`scripts/backup-talos.sh`](./scripts/backup-talos.sh)
- **Validation Benchmarks &amp; Case Study:** [`docs/validation-case-study.md`](./docs/validation-case-study.md)
- **Measured OpenFOAM Corpus Results:** [`corpus/README.md`](./corpus/README.md)
- **Spatial Mesh Codec Specification:** [`docs/spec/mesh-cells-v1.md`](./docs/spec/mesh-cells-v1.md)
- **Architecture Plans &amp; Example Worker:** [`docs/plans/`](./docs/plans/) · [`examples/workbench-plugin/`](./examples/workbench-plugin/)
- **Track Attributions (MIT):** `crates/talos-lapsim/tracks/ATTRIBUTION.md` in the `talosci-lapsim` repository
- **Contact:** [hello@talosci.com](mailto:hello@talosci.com)
- **License** · [GNU Lesser General Public License, version 3 only](./LICENSE) (`LGPL-3.0-only`), incorporating [GNU GPLv3](./docs/GPL-3.0.txt)

Copyright (c) 2026 Tanmay Sheoran (TalosCI). TalosCI is free to use at work and self-host without seat fees. You can write proprietary plugins and integrate TalosCI into internal pipelines without open-sourcing your own tools; modifications distributed to TalosCI itself must be shared back under the same license. See [LICENSE](./LICENSE) and [GNU GPLv3](./docs/GPL-3.0.txt).

## Everyday version control

Use `talos diff` for unstaged edits, `talos add -p PATH` to choose text hunks, and `talos diff --staged` to check the next snapshot. Save unfinished work with `talos stash push -u`. Recover a moved tip with `talos reflog` and `talos branch recovered 'HEAD@{1}'` after checking the entry.

Fetch with `talos fetch origin` before merging or rebasing. Ordinary pushes require a fast-forward. Use `talos push --force-with-lease origin experiment` only after checking the last observed tip. Release tags travel separately with `talos push origin --tags` and `talos fetch origin --tags`.

`talos log` puts the newest commit first by the actual moment it was made, so teammates in different time zones see the same order. Use `--time local`, `utc` or `author` to choose the clock. A date such as `--since 2026-12-24` starts at midnight UTC. Your commits record your UTC offset, which stays in the history and is visible to anyone who can read it. To store plain UTC instead, run `talos config --global history.record_offset false`. See [dates and time zones](docs-site/src/content/docs/reference/cli.md#dates-and-time-zones).

On Unix, Talos syncs new and newly adopted content and its directories before publishing a dependent branch, tag or index record. This needs storage that honors sync requests, so keep backups. See [when a write is saved](docs-site/src/content/docs/handbook/store.md#when-is-a-write-saved), [what to do if one fails](docs-site/src/content/docs/handbook/restore.md#if-a-storage-write-fails) and the [qualification report](reports/cas-power-loss-durability.html).

### Hosted transfers

To see whether a branch moved, run `talos fetch --check-tip origin main`. It compares
the remote tip with local tracking and leaves the repository untouched. Run
`talos fetch origin main` to download and verify the history, even when the tips match.

Batching is the default for compatible hosted transfers. The built-in HTTPS client
uses `TALOS_TRANSFER_MODE=auto` and checks support for each operation. Account servers
advertise batch checks, reads and writes by default. If support is missing, ordinary
transfers use the legacy requests. Your usual commands stay the same.

```bash
talos fetch origin main
talos push origin main
```

Use `TALOS_TRANSFER_MODE=legacy` to skip negotiation or `TALOS_TRANSFER_MODE=batch`
to require batching. See [server defaults and rollback](docs/DEPLOYMENT.md#testing-hosted-batch-transfers).

A hosted clone with `--depth` or `--filter blob:none` selects one branch and requires
`subset-v1`, which remains off by default. If the server lacks support, the clone stops before initialization.
See [how to deepen a clone and hydrate files](docs-site/src/content/docs/handbook/interchange.md#hosted-transfers).

Small pushes to a long history are faster because Talos visits each unchanged file
once instead of once per snapshot. In a [local test](research/benchmarks/hosted_pairs/README.md#small-pushes-to-a-long-history)
with 151 snapshots of 64 files, the median push fell from 3.03 s to 0.37 s, and from
8.02 s to 0.87 s with three people pushing at once. Short histories gain less.

Leave `TALOS_GROUP_INSTALL` and `TALOS_PUBLICATION_PREFLIGHT` unset for normal use.
Set the second to `0` only to restore the older, slower check. See the
[server settings](docs/DEPLOYMENT.md#server-experiments).
The server checks path locks even for mode-only changes and confirms the entire
required history before publishing a branch or tag. If a push reports pending
audit recovery, fetch and inspect the remote state before retrying.

[How a one-file push went from 274 requests to 10](https://talosci.com/research/transfer-performance/)
walks through the [loopback HTTPS measurements](research/benchmarks/transfer_study/README.md#hosted-transfer-diagnostics),
including a one-file fetch that looked slower. [Longer runs](research/benchmarks/hosted_pairs/README.md#small-fetches)
found little difference. The [handbook](docs-site/src/content/docs/handbook/transfer-performance.md)
shows how to compare modes on a test server. Results on real networks remain open. The [verification lab](research/benchmarks/transfer_limits/README.md)
shows why the server checks stored bytes again on a repeat push.

Before opening existing projects, read the [upgrade and recovery guide](docs-site/src/content/docs/handbook/restore.md). Upgrade all writers sharing a remote. See the [CLI reference](docs-site/src/content/docs/reference/cli.md) and [architecture registry](docs/ARCHITECTURE.yaml).

## Future enhancements

The [backlog](docs/FUTURE_ENHANCEMENTS.md) lists open work, outstanding release checks, acceptance criteria and recently completed items.
