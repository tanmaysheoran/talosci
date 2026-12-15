# TalosCI (`talosci`) — Session Handoff & Project Context

> **Read this file + [`PLAN.md`](./PLAN.md) first when starting a new chat in this workspace.**
> All key architectural, strategic, and stack decisions below were already debated and locked in during planning on 2026-12-14. Do not re-open them unless the user asks.

---

## 1. What We Are Building

**TalosCI (`talosci`)** is an **Apache 2.0 open-source Engineering Version Control System + Simulation CI/CD Platform** built natively for motorsport (starting with Formula Student / FSAE and university labs, with a clear open-core path into GT3, WEC, and Formula 1).

It has **two tightly integrated layers**:
1. **Part 1 — Talos VCS (The Base):** A brand-new, standalone version control & content-addressed artifact store built from scratch in Rust — **NOT wrapping Git or DVC** — designed natively for large binary engineering artifacts (CAD STEP/STL, meshes, CFD cases, aero maps, vehicle setups), FastCDC chunk deduplication, lazy/sparse workspace checkouts, binary locking, and Nix-style immutable **Derivation** provenance records.
2. **Part 2 — Talos CI (The Pipeline, Physics, UI & Agent Layer):** Built directly on top of Talos VCS — declarative simulation DAGs (`talos.yaml`), content-addressed stage memoization, multi-fidelity physics workers (fast PR aero + Dockerized OpenFOAM + Rust QSS lap-time simulator), automated engineering regression gates, an immutable FIA ATR-style compute audit ledger, a browser 3D/DAG/lap-time PR diff UI, and a **first-class MCP server (`talos mcp`)** for LLM agents (Claude, OpenAI/Codex, Cursor, etc.).

**Explicit Scope Cut (Important):**
- We are focusing on **DVC + GitHub Actions rebuilt natively for engineering simulation**.
- We intentionally **deferred** a Nominal/ATLAS-style live high-rate trackside telemetry database & edge rig agent to **v1.0+** (where track telemetry correlation can plug cleanly into the DAG as just one more stage type).

---

## 2. Locked-In Technical Decisions

| Decision | Choice | Why |
|---|---|---|
| **Project Name** | `talosci` (CLI binary: `talos`) | Distinct, DevOps-native, avoids overused names like "Apex". |
| **License** | **Apache 2.0** (Open-Core model) | Maximum F1 hiring credibility + zero-friction adoption by Formula Student teams and universities; commercial enterprise layer (SSO/RBAC, air-gapped HPC, proprietary CAD/CFD/ATLAS adapters, FIA ATR audit packs) stays cleanly separable later. |
| **VCS Strategy** | **New standalone VCS (`.talos/`)** | Git's line-diff model, whole-blob packfiles, and lack of native artifact typing / provenance derivations force fragile Git + LFS + DVC hacks. Talos VCS unifies content-addressed chunking, typed engineering artifacts, and derivation lineage in one engine. |
| **Core Stack (Option B)** | **Rust Core** (`talos-core`, `talos-lapsim`, PyO3 bindings) + **Python 3.13 / `uv`** (CLI, FastAPI server, physics/CFD workers, MCP server) + **React / TypeScript / Three.js** (Diff & Review UI) | Fast weekend velocity, blazing-fast hashing/chunking/lap-sim in Rust, Python ecosystem for aero/OpenFOAM/FSAE contributors, matches builder's existing public portfolio style. |
| **LLM Integration** | **First-class MCP Server (`talos mcp`)** | Supports stdio (Claude Code, Codex, Cursor, Antigravity) & Streamable HTTP; exposes safe read/diff/lineage/audit tools + budget-capped, auditable experiment execution tools. |
| **Binary CAD Merging** | **No fake 3-way binary B-Rep merge** | Mechanical B-Rep / feature-tree CAD suffers from the topological naming problem. Talos VCS uses structured 3-way merge for YAML/JSON/code + advisory/exclusive locks, 3D visual/geometric diffs, and explicit branch comparison for STEP/STL binaries. |

---

## 3. Builder Profile, Goals & Non-Negotiable Constraints

- **Builder:** Tanmay Sheoran — B.Tech Aerospace Engineering (SRM), 5+ years Senior Backend SWE (C#/.NET, Python/FastAPI, Rust, gRPC, Docker, React/TS, MCP servers).
- **Existing Public Portfolio Reference:** `ai.pdf` (Rust core + Python/TS SDKs + golden-fixture parity tests + MCP), `monospace.email` (Python CLI + MCP + 140+ tests), `fastapi-audit` (PyPI async multi-tenant audit middleware). Maintain that same level of engineering discipline (deterministic tests, golden fixtures, clean architecture, real CI).
- **Three Simultaneous Goals:**
  1. **Immediate F1 Hiring Leverage:** Public, inspectable, high-signal engineering proof-of-work relevant to F1 software roles (e.g., Williams Developer Tooling for aero/VD engineers, Alpine, Red Bull, Mercedes, McLaren, Canopy Simulations, VI-grade, McLaren Applied).
  2. **Real Open-Source Adoption (Student & College Wedge):** Solve real pain for Formula Student / FSAE teams (600+ teams worldwide, including alumni access to SRM and Indian/UK teams) and aerospace/mechanical college labs — especially auto-generating **FSAE Design Event Evidence Packs** judged by real F1 engineers at Silverstone/Hockenheim.
  3. **Credible Open-Core Path to Pinnacle Motorsport:** Formula Student $\rightarrow$ GT3/GT4/LMP2 paid pilots $\rightarrow$ WEC/OEM/F1 complementary enterprise orchestration & FIA ATR compliance layer.
- **Hard Operational Constraints:**
  - Full-time job, zero months financial runway, supports family — **must be built in shippable weekend milestones** with public working proof early.
  - **Anti-Trap Rule:** Do NOT turn this into an unshipped 6-month monolith. Every phase must produce a runnable, tested vertical deliverable.
  - **Clean IP Hygiene:** 100% motorsport domain (zero overlap with employer's financial/investment domain); developed on personal hardware/time under Apache 2.0.
- **Working Style:** Concise, direct, technically rigorous, zero hype/corporate fluff.

---

## 4. Competitive Landscape & Market Gap (Summary)

Why TalosCI occupies a real white space:
- **F1 Legacy PLM/SPDM** (Siemens Teamcenter, Dassault 3DEXPERIENCE, Ansys Minerva): Heavy check-out/check-in vaults built for manufacturing BoMs, expensive, brittle custom glue for simulation CI/CD.
- **"Git for CAD" Startups** (Onshape, AllSpice.io, Bild/Duro, CoLab, Zoo/KittyCAD): Either closed cloud CAD (Onshape), PCB-only (AllSpice), file-locking PDM, or 3D comment review — none run content-addressed simulation DAGs + physics regression gates.
- **Hardware/Sim CI & Telemetry** (Nominal, Sift, Rescale, Istari Digital): Closed-source enterprise defense/aerospace tools ($100k–$1M+/yr); Nominal/Sift focus on post-test telemetry verification rather than upstream geometry $\rightarrow$ CFD $\rightarrow$ lap-time lineage.
- **Motorsport Incumbents** (Canopy Simulations, McLaren ATLAS, VI-grade, MoTeC): Closed commercial tools; none provide an open-source, Git-like engineering VCS + simulation CI engine accessible to Formula Student, colleges, and GT teams.

### 3-Tier Ethical Data Strategy (Crucial for Student + F1 Trust)
Never secretly scrape or train on private user CAD/CFD files (that kills both top FSAE adoption and future F1 trust). Enforce three explicit tiers from day one:
1. **Tier 1 — Opt-In Anonymized Engine Telemetry:** Zero geometry/IP. Only mesh cell counts, solver exit/divergence signatures, convergence curves, cache hit rates, timings $\rightarrow$ powers auto-healing CFD diagnostics.
2. **Tier 2 — Opt-In Public "Open Commons" Repos:** Free hosted UI / compute credits / verified Design Event & portfolio badges for **public** repos (especially **post-season** FSAE archives in Aug–Oct, licensed CC-BY / Apache-2.0) $\rightarrow$ builds an open motorsport benchmark dataset & legitimately trained fast pre-screening aero surrogates.
3. **Tier 3 — Air-Gapped / Zero-Retention Private Mode (`--offline`):** Guaranteed zero outbound data. Essential bridge for in-season teams, GT3, WEC, and F1.

---

## 5. Local Machine Environment (Verified 2026-12-14)

- **Workspace Path:** `/home/tanmay-dev-server/Documents/code/talosci`
- **Already Installed:**
  - `python3`: `3.13.5`
  - `uv`: `0.13.8`
  - `node`: `v24.22.3` (`npm` installed)
  - `docker`: `26.1.5`
  - `git`: installed
- **Needs Installation in Phase 0:**
  - Rust toolchain (`rustup`, `rustc`, `cargo`) — not currently in `~/.cargo/bin`
  - `maturin` (via `uv`) for building Rust $\leftrightarrow$ Python (PyO3) extensions

---

## 6. Workbench & Production Readiness Scope

[`WORKBENCH_PLAN.md`](./WORKBENCH_PLAN.md) extends [`PLAN.md`](./PLAN.md). Local `talos ui`
and `talos serve` share the GitHub-style React UI (`react-router` 8), repository-scoped API,
file/folder/zip uploads, native STL & STEP/IGES 3D model analysis with custom regulation & keep-out
overlays, Pull Requests with 3D-pinned comments / auto-CI / webhooks, persistent Actions with
cancellation, live residual & force-coefficient convergence charts, 3D surface `Cp`/`p`/`|U|`/`wss`
fields, interactive Rust lap-sim preview & GPS/CSV/GPX track import, CAS GC with open-PR root
protection, OIDC & GitHub SSO, and viewer registry. Hosted projects live under the data directory
and run from isolated workspaces; any signed-in user can create projects. Real OpenFOAM CFD (on any
STL, STEP assembly, or uploaded OpenFOAM case directory) runs either locally behind
`--allow-docker-workers` or distributed across lab workstations and university Slurm HPC clusters
via `talos worker start`. See [`docs/DEPLOYMENT.md`](./docs/DEPLOYMENT.md) and the
[Quick Start](./README.md#quick-start) for building, hosting, and connecting compute workers.
