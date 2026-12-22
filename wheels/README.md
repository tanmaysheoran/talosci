# Local plugin packages

TalosCI's domain plugins live in their own repositories and are not published to a package index
yet. `uv` resolves them from this directory through `find-links` in [pyproject.toml](../pyproject.toml).
Keep the directory in place even when it holds no packages: `uv` needs it to read the project.

| File | Built from | Used by |
| :--- | :--- | :--- |
| `talosci_motorsport-0.3.0-py3-none-any.whl` | [talosci-motorsports](https://github.com/tanmaysheoran/talosci-motorsports) | `aero`, `motorsport`, `all` |
| `talosci_openfoam-0.3.0-py3-none-any.whl` | [talosci-openfoam](https://github.com/tanmaysheoran/talosci-openfoam) | `openfoam`, `motorsport`, `all` |
| `talosci_lapsim_plugin-0.3.0-py3-none-any.whl` | [talosci-lapsim/plugin](https://github.com/tanmaysheoran/talosci-lapsim/tree/main/plugin) | `lapsim`, `motorsport`, `all` |
| `talosci_lapsim-0.2.1.tar.gz` | [talosci-lapsim/crates/talos-lapsim-py](https://github.com/tanmaysheoran/talosci-lapsim/tree/main/crates/talos-lapsim-py) | `lapsim`, `motorsport`, `all`, `lapsim-only` |

Build them from [checkouts next to this one](../README.md#3-build-the-simulation-plugins), or name the directory that holds the checkouts. An existing `talosci-motorsport` checkout takes precedence over `talosci-motorsports`.

```bash
bash scripts/build-plugins.sh
bash scripts/build-plugins.sh ~/src
bash scripts/build-plugins.sh --only openfoam
```

Then add the components you need:

```bash
uv sync --locked --extra motorsport
```

The base install and the `ci`, `server`, `mcp`, `cad` and `sso` extras need none of these files.

The packages are build products. Git ignores them, so do not commit them. Pass this directory to the
installer with `TALOS_PLUGIN_DIR`, or set `TALOS_PLUGINS` to include them in a container image.
