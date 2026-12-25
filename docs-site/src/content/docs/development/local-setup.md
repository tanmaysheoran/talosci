---
title: Local setup
description: Set up a TalosCI source checkout, build the Rust, Python and web parts, and run the same checks as CI.
sidebar:
  order: 2
---

This page sets up a source checkout for development. To install TalosCI only to use it, use the one-line installer instead (see [Testing and release](/development/testing-and-release/#installer-and-update-flow) for how it works).

## Prerequisites

| Tool | Version | Needed for |
| --- | --- | --- |
| Rust and Cargo | 1.88 or later | Building `talos-core` and its PyO3 extension, and the lap solver when you use it |
| C compiler | Any recent one | Native dependencies built by Cargo |
| [uv](https://docs.astral.sh/uv/) | Current | Python environments, extras and builds |
| Python | 3.11 or later. The checkout pins 3.13 in `.python-version` and CI uses 3.13 | CLI, pipelines, server, tests |
| Node.js and npm | Node 22 or later. CI uses 22.22 | Building and testing the Workbench in `web/`, and building plugins |
| Docker | Optional | Container image, Compose stacks, and the OpenFOAM plugin's workers |

:::caution[Rust version]
The workspace `Cargo.toml` declares `rust-version = "1.82"`, but the locked `globset` dependency needs Rust 1.88. The installer checks for 1.88 for this reason. Use 1.88 or later.
:::

## Sync the Python environment

The root `pyproject.toml` uses `maturin` as its build backend. `uv sync` therefore compiles `crates/talos-py` into `talos_ci._native` and installs the `python/` package into `.venv`.

For host development, sync the host extras and the `dev` dependency group. This needs no plugins or sibling checkouts:

```bash
uv sync --locked --extra mcp --extra cad --extra fluent --extra sso
```

The `dev` group adds `maturin`, `pytest`, `ruff` and `scipy`. Add `--no-dev` only to reproduce a user install.

Every extra includes the base VCS:

| Extra | Adds |
| --- | --- |
| `ci` | Pipeline runner, gates and generic reports (`pyyaml`, `pydantic`, `numpy`, `pyarrow`) |
| `server` | `ci` plus FastAPI, Uvicorn, Argon2 and WebSockets for the Workbench and API |
| `mcp` | `ci` plus the MCP SDK |
| `cad` | `cascadio` and `trimesh` for STEP and IGES; `cadquery-ocp-novtk` for analytic FreeCAD shapes |
| `fluent` | `h5py` and NumPy for Fluent HDF5 mesh and field previews with `server` |
| `sso` | `server` plus PyJWT for OIDC token checks |
| `aero` | `ci` plus the `talosci-motorsport` plugin, which brings NeuralFoil |
| `lapsim` | `ci` plus `talosci-lapsim-plugin` and the standalone `talosci-lapsim` |
| `openfoam` | `ci` plus the `talosci-openfoam` plugin |
| `motorsport` | `aero`, `lapsim` and `openfoam` |
| `all` | Every component above |

Base modules must keep working with no extras installed. CI checks this in a bare environment, as described in [Architecture](/development/architecture/#optional-extras).

### Build the plugins

The last five extras install packages from three sibling repositories. They are not on a package index yet, so `uv` looks for them in `wheels/`. [Clone the plugins](/start/installation/#simulation-plugins) next to this checkout:

```text
code/
├── talosci/
├── talosci-lapsim/
├── talosci-motorsports/
└── talosci-openfoam/
```

The builder also accepts the original `talosci-motorsport/` directory and uses it first if both exist. The package name stays `talosci-motorsport`. Build the packages and sync the extras you want:

```bash
bash scripts/build-plugins.sh
uv sync --locked --extra all
```

The script builds each plugin's Workbench bundle and Python wheel from a temporary copy, including uncommitted changes. The lap solver is packaged as source and compiled when you install it. Git ignores the built files. Pass `--only motorsport`, `--only openfoam` or `--only lapsim` to build one, or name another directory that holds the checkouts.

After changing a plugin, build it again and reinstall it, because its version has not changed:

```bash
bash scripts/build-plugins.sh --only motorsport
uv sync --locked --extra all --reinstall-package talosci-motorsport
```

Then restart any running server. You do not need to rebuild `web/`.

### Rebuild after Rust changes

uv does not rebuild the project when only Rust sources change. After editing `crates/talos-core` or `crates/talos-py`, force a rebuild of the package:

```bash
uv sync --locked --extra mcp --extra cad --extra fluent --extra sso --reinstall-package talosci
```

After changing the lap solver, run `build-plugins.sh --only lapsim` and pass `--reinstall-package talosci-lapsim`.

### Run the CLI from the checkout

```bash
uv run --no-sync talos --help
.venv/bin/talos status
```

`--no-sync` runs the installed environment without re-resolving extras.

## Rust workspace

The workspace members are `talos-core` and `talos-py`. CI builds the PyO3 crate through Python, so it excludes it from Cargo checks:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --exclude talos-py --all-targets -- -D warnings
cargo test --workspace --exclude talos-py --no-fail-fast
```

`talos-core` also has a Criterion benchmark and ignored measurement tests:

```bash
cargo bench -p talos-core --bench mesh_codec
cargo test --release -p talos-core --test m6_measurements -- --ignored --nocapture
```

Optional Cargo features `profile-polymesh` and `polymesh-readahead` exist for polyMesh profiling and Linux read-ahead. They are off by default.

## Python checks

These match the Python CI job:

```bash
uv run --no-sync ruff check python tests
uv run --no-sync pytest -v
```

The host tests use a small fixture plugin in `tests/plugins/`, so they need none of the real ones. Each plugin repository tests its own code; see its README.

Pytest reads `testpaths = ["tests"]` from `pyproject.toml`. Ruff uses a 100-character line length and targets Python 3.11.

## Workbench

```bash
npm --prefix web ci
npm --prefix web run build      # tsc type-check, then vite build into web/dist
npm --prefix web test           # Vitest unit tests under web/src
```

For UI work, run the API and the Vite dev server side by side. `web/vite.config.ts` proxies `/api` and `/ws` to `127.0.0.1:8080`:

```bash
uv run --no-sync talos ui --port 8080     # terminal 1
npm --prefix web run dev                  # terminal 2
```

`talos ui` and `talos serve` serve the built `web/dist` themselves, so rebuild after UI changes if you test through port 8080 directly.

End-to-end browser tests are covered in [Workbench and API](/development/workbench-and-api/#tests).

## Site, installer and containers

```bash
python3 scripts/check-site.py     # site assets, JS syntax, installer extras, README links
shellcheck site/install.sh scripts/build-plugins.sh
docker compose config --quiet
docker compose build
```

The image contains no plugins by default. To include some, build them first and name them:

```bash
bash scripts/build-plugins.sh
TALOS_PLUGINS=motorsport docker compose build
```

`TALOS_PLUGINS` accepts `aero`, `lapsim`, `openfoam` and `motorsport`, separated by commas.

## Standalone LapSim

The lap simulator installs and runs without TalosCI. From a `talosci-lapsim` checkout:

```bash
lap_env="$HOME/.venvs/talos-lapsim"
uv venv --python 3.13 "$lap_env"
uv pip install --python "$lap_env/bin/python" ./crates/talos-lapsim-py
"$lap_env/bin/talos-lapsim" circuits
"$lap_env/bin/python" -m unittest discover -s crates/talos-lapsim-py/tests
```

## Related

- [Architecture](/development/architecture/)
- [Testing and release](/development/testing-and-release/)
- [Configuration reference](/reference/configuration/)
- [CLI reference](/reference/cli/)
