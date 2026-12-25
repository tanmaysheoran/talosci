---
title: Installation
description: Install TalosCI with the one-line installer or from a source checkout, and choose the optional components you need.
sidebar:
  order: 2
---

There are two supported paths: the installer for Linux and macOS, or working from a source checkout. Both give you version control on its own. Add the Workbench, pipelines and simulation plugins when you need them.

## One-line installer

On Linux or macOS, with a C compiler available:

```bash
curl -fsSL https://talosci.com/install.sh | sh
```

Name optional components after `sh -s --`:

```bash
curl -fsSL https://talosci.com/install.sh | sh -s -- server cad
```

The script builds TalosCI from source in `~/.local/share/talosci` and links `talos` into `~/.local/bin`. It downloads `uv` and Rust into that same folder if they are missing and never uses `sudo`. The `server`, `sso` and `all` components also need Node.js 22 or later and npm.

Manage the installation with `talos` itself:

```bash
talos install          # list components and show which are installed
talos install cad mcp  # add components, keeping the ones you have
talos update           # update to the latest version with the same components
```

To remove components, run the install script again and name only the components you want to keep. Set `TALOS_REF` to install a specific branch, tag or commit; `talos update` then follows that ref.

`talos` checks GitHub once a day in the background and tells you after a command when the tracked branch has a newer commit. Set `TALOS_NO_UPDATE_CHECK=1` to turn this off.

## Source checkout

You need Rust 1.88 or later with Cargo, [uv](https://docs.astral.sh/uv/), and Python 3.11 or later. The checkout defaults to Python 3.13. The installer and the commands below use `main`, which includes the 0.3 plugin API and [hosted transfer modes](/reference/configuration/#hosted-https-transfers).

```bash
git clone --branch main https://github.com/tanmaysheoran/talosci.git
cd talosci
uv sync --locked --no-dev
talos="$PWD/.venv/bin/talos"
"$talos" init ./my-model
```

That installs the VCS, CLI and remote sync without the browser UI or simulation solvers. `uv run --no-sync talos` runs the installed CLI without changing the selected extras.

### Choose components

Every extra includes the base VCS. Pass `--extra` once for each component you want, or select `all`.

| Extra | Includes | Adds |
| --- | --- | --- |
| `ci` | VCS | Pipeline runner, gates and generic reports. No solvers |
| `server` | `ci` | Local or hosted Workbench and API |
| `mcp` | `ci` | MCP tools for engineering agents |
| `cad` | VCS | STEP, IGES and uncached FreeCAD BRep tessellation |
| `fluent` | VCS | Fluent HDF5 boundary and field decoding. Install alongside `server` on the Workbench host. |
| `sso` | `server` | OIDC token verification for single sign-on |
| `aero` | `ci` | Motorsport plugin: wing geometry, NeuralFoil, aero maps, examples and design reports |
| `lapsim` | `ci` | Lap simulation plugin and its solver |
| `openfoam` | `ci` | OpenFOAM plugin: CFD workers and studies |
| `motorsport` | `aero`, `lapsim`, `openfoam` | Full rear-wing workflow |
| `all` | `motorsport`, `server`, `sso`, `cad`, `fluent`, `mcp` | All optional components |

For example, to build the Workbench and CAD inspection support from a checkout:

```bash
uv sync --locked --no-dev --extra server --extra cad
```

When you change extras later, include every component you want to keep in the `uv sync` command.

## Simulation plugins

`aero`, `lapsim`, `openfoam`, `motorsport` and `all` need plugin packages that live in separate repositories. They are not on a package index yet, so build them locally first. You need uv, Rust, Node.js 22 or later and npm.

From the TalosCI 0.3 checkout, clone any missing repositories and build the plugins:

```bash
git clone https://github.com/tanmaysheoran/talosci-motorsports.git ../talosci-motorsports
git clone https://github.com/tanmaysheoran/talosci-lapsim.git ../talosci-lapsim
git clone https://github.com/tanmaysheoran/talosci-openfoam.git ../talosci-openfoam
bash scripts/build-plugins.sh
uv sync --locked --no-dev --extra motorsport
```

The script writes the packages to `wheels/`. Add `--only openfoam` to build one plugin, or name another directory that holds the checkouts.

To install from a host commit available on GitHub, point the installer at the same commit and give it the absolute path to the packages:

```bash
TALOS_REF="$(git rev-parse HEAD)" TALOS_PLUGIN_DIR="$PWD/wheels" sh site/install.sh server motorsport
```

This pins the host to that commit. Set `TALOS_REF` to a compatible branch to follow updates instead. Later `talos install` and `talos update` runs reuse those packages. Set `TALOS_PLUGIN_DIR` again to add another plugin, or when an update asks for newer packages.

Restart a running Workbench server after adding or removing a plugin. Its views come with the package, so you do not rebuild the browser UI.

:::caution
Plugins run with the same access as TalosCI itself. Install only packages you built or trust.
:::

### Lap simulator only

`lapsim-only` installs the standalone simulator without the VCS. It uses the same directory:

```bash
TALOS_PLUGIN_DIR="$PWD/wheels" sh site/install.sh lapsim-only
talos-lapsim circuits
```

:::note
OpenFOAM itself is not installed by any of these commands. The fast rear-wing profile runs without it; CFD profiles need an OpenFOAM installation or the OpenFOAM 2406 container image. See the [CFD workflow guide](/modelling/cfd-workflow/).
:::

## Next steps

- [Create your first repository](/start/first-repository/)
- [Set up a source checkout for development](/development/local-setup/)
- [Write a plugin](/development/plugins-and-mcp/)
