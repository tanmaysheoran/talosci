# TalosCI (`talosci`)

Apache 2.0 open-source **Engineering Version Control System + Simulation CI/CD Platform** built natively for motorsport.

- **Part 1 — Talos VCS:** Standalone Rust content-addressed version control engine (`.talos/`) with FastCDC + BLAKE3 + Zstd chunk storage, lossless byte-exact spatial mesh encoding (`mesh-cells-v1`) with fast cell-level diff and reduced-resolution UI preview decoding, typed engineering artifacts, SQLite WAL index, lazy hydration, binary CAD locking, and Nix-style immutable `Derivation` records.
- **Part 2 — Talos CI:** Declarative simulation DAGs (`talos.yaml`), content-addressed memoization, multi-fidelity aero/CFD workers, deterministic Rust QSS lap-time simulation (`talos-lapsim`), tamper-evident FIA ATR compute audit ledger, browser 3D/DAG/lap-time PR diff UI, and a first-class MCP server (`talos mcp`).

See [`PLAN.md`](./PLAN.md) and [`MESH_CODEC_PLAN.md`](./MESH_CODEC_PLAN.md) for the full architecture and codec specification.

## Development Quickstart

```bash
# Build & test Rust workspace
cargo test --workspace

# Build PyO3 extension and install Python CLI in editable mode
uv sync --dev
uv run maturin develop --manifest-path crates/talos-py/Cargo.toml

# Run Python test suite
uv run pytest

# Check Talos CLI
uv run talos --help
```
