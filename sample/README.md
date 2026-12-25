# Sample models

Two small projects made for TalosCI, each with a complete commit history. The homepage shows both. They were modelled from scratch by the scripts in this folder and use the repository's Apache 2.0 license, so you can reuse them.

| Project | Made with | Latest files here | Commits |
| --- | --- | --- | --- |
| [Diving helmet](diving-helmet) | Blender 4.5 | `helmet.blend` | Block out the main shapes → Add windows and grilles → Add bolts, valves and crest → Dent the copper → Weather the copper and brass |
| [Compressor wheel](compressor-wheel) | CadQuery 2.8 | `wheel.step`, `wheel.yaml` | Turn the hub → Add six blades → Add splitter blades → Cut the drive nose → Bend the blades back 8° |

`history.talosbundle` in each folder holds all five commits and every file in them, including the STL and GLB exports.

## Open a project

Run these from the repository root:

```bash
talos bundle verify sample/compressor-wheel/history.talosbundle
talos bundle restore sample/compressor-wheel/history.talosbundle ~/compressor-wheel
cd ~/compressor-wheel
talos log
```

See what bending the blades changed. Use the last two commit IDs from `talos log`:

```bash
talos diff 185d8d1b f44edc5f --heatmap
```

For the helmet, `talos diff 8b8a8a3e 4ee5a7ec --heatmap` measures the dents. `talos ui --open` shows either project in the browser. It needs the `server` component, and the wheel's STEP file also needs `cad`.

## Rebuild the models

The scripts need Python packages that TalosCI itself doesn't use, so keep them in separate environments:

```bash
uv venv --python 3.11 blender-env
uv pip install --python blender-env/bin/python "bpy>=4.5,<5" numpy --extra-index-url https://download.blender.org/pypi/
uv venv --python 3.12 cad-env
uv pip install --python cad-env/bin/python cadquery trimesh rtree scipy numpy pillow
```

Then build every step, its exports and its picture:

```bash
export BLENDER_PYTHON="$PWD/blender-env/bin/python" CAD_PYTHON="$PWD/cad-env/bin/python"
sample/diving-helmet/scripts/build.sh
sample/compressor-wheel/scripts/build.sh
```

The scripts write to `versions/`, `web/` and `renders/` beside them, and Git ignores those folders. Rendering the pictures takes most of the time.

## Update the homepage

These tools connect the projects to the site. They need `talos` on your `PATH`, [gltfpack](https://github.com/zeux/meshoptimizer/tree/master/gltf) and the packages from `npm ci --prefix web`.

| Tool | What it does |
| --- | --- |
| `tools/commit.sh <project>` | Starts a repository with `talos init`, commits the five steps and writes the bundle |
| `tools/changes.sh` | Colors the edited surfaces with the distances from `talos diff` |
| `tools/pack.sh` | Compresses the models into `site/models` |
| `tools/page.py` | Writes the homepage hero and comparison from the two histories |
| `tools/pictures.mjs [name]` | Takes the line drawings and comparison pictures from the 3D views |

`page.py` reads the repositories in `sample/<project>/repo`. Restore a bundle to that folder to use the published history. New commits get new IDs, so run `page.py` and `python3 scripts/quality/assemble.py` after `commit.sh`.

## Not part of an install

`.gitattributes` leaves this folder out of source archives, so the TalosCI installer never downloads it. Clone the repository to get the samples.
