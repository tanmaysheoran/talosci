---
title: Installation
description: Install TalosCI with the one-line installer or from a source checkout, and choose the optional components you need.
sidebar:
  order: 2
---

There are two supported paths: the installer for Linux and macOS, or working from a source checkout.

## One-line installer

On Linux or macOS, with a C compiler available:

```bash
curl -fsSL https://talosci.com/install.sh | sh
```

Name optional components after `sh -s --`:

```bash
curl -fsSL https://talosci.com/install.sh | sh -s -- server cad
```

The script builds TalosCI from source in `~/.local/share/talosci` and links `talos` into `~/.local/bin`. It downloads `uv` and Rust into that same folder if they are missing and never uses `sudo`. The `server`, `sso` and `all` components also need Node.js 22 or later and npm. Use `lapsim-only` if you want the standalone lap simulator without the VCS.

Manage the installation with `talos` itself:

```bash
talos install          # list components and show which are installed
talos install cad mcp  # add components, keeping the ones you have
talos update           # update to the latest version with the same components
```

To remove components, run the install script again and name only the components you want to keep. Set `TALOS_REF` to install a specific branch, tag or commit; `talos update` then follows that ref.

`talos` checks GitHub once a day in the background and tells you after a command when the tracked branch has a newer commit. Set `TALOS_NO_UPDATE_CHECK=1` to turn this off.

## Source checkout

You need Rust 1.88 or later with Cargo, [uv](https://docs.astral.sh/uv/), and Python 3.11 or later. The checkout defaults to Python 3.13.

```bash
uv sync --locked --no-dev
talos="$PWD/.venv/bin/talos"
"$talos" init ./my-model
```

That installs the VCS, CLI and remote sync without the browser UI or simulation solvers. `uv run --no-sync talos` runs the installed CLI without changing the selected extras.

### Choose components

Every extra includes the base VCS. Pass `--extra` once for each component you want, or select `all`.

| Extra | Includes | Adds |
| --- | --- | --- |
| `ci` | VCS | Pipelines, geometry and OpenFOAM workers, reports |
| `aero` | `ci` | NeuralFoil fast aero worker |
| `lapsim` | `ci` | LapSim plugin and lap worker |
| `motorsport` | `aero`, `lapsim` | Full fast rear-wing workflow |
| `server` | `ci` | Local or hosted Workbench and API, without LapSim or NeuralFoil |
| `mcp` | `ci` | MCP tools for engineering agents |
| `cad` | VCS | STEP/IGES tessellation |
| `sso` | `server` | OIDC token verification for single sign-on |
| `all` | `motorsport`, `server`, `sso`, `cad`, `mcp` | All optional components |

For example, to build the Workbench and CAD inspection support from a checkout:

```bash
uv sync --locked --no-dev --extra server --extra cad
```

When you change extras later, include every component you want to keep in the `uv sync` command.

:::note
OpenFOAM is not installed by these commands. The fast rear-wing profile runs without it; CFD profiles need an OpenFOAM installation or the OpenFOAM 2406 container image. See the [CFD workflow guide](/modelling/cfd-workflow/).
:::

## Next steps

- [Create your first repository](/start/first-repository/)
- [Set up a source checkout for development](/development/local-setup/)
