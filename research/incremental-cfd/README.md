# A W12-inspired car for incremental CFD

[Explore in Three.js](https://tanmaysheoran.github.io/talosci/research/w12/) ·
[STEP assembly](https://tanmaysheoran.github.io/talosci/research/w12/w12.step) ·
[GLB](https://tanmaysheoran.github.io/talosci/research/w12/w12.glb) ·
[Measured runs](results/)

This is an independent parametric model of a 2021-style Formula One car. It is
designed for controlled geometry edits. It is not Mercedes CAD, a scan, a
manufacturing drawing, or a prediction of the performance of the real car.

![Three-quarter view of the research assembly](../../site/research/w12/poster.webp)

## Rebuild the assembly

On Linux, install `uv`, a C++ runtime and the system GL/GLU libraries (on
Ubuntu, `libgl1 libglu1-mesa`). From the repository root:

```sh
cd research/incremental-cfd
uv venv --python 3.12
source .venv/bin/activate
uv pip install -r requirements.txt
python vehicle.py --individual
python verify.py build/w12
python vehicle.py --out build/plus-two --flap-delta-deg 2
```

`vehicle.py` writes a named, coloured STEP assembly, `parts.json`, and a GLB
with one selectable node per part. `--individual` adds `parts/<group>/<name>.step`
in assembly coordinates. The Python definitions retain the design parameters;
STEP retains the solid geometry but not the Python feature history. Keep the
same coordinate system when replacing parts.

For the published baseline, `python verify.py ../../site/research/w12`
checks 165 selectable nodes in nine groups and 179 STEP solids. Some logical
parts, such as tyre pinstripes, contain several solids. The check matches
imported solids by bounds, compares volumes, verifies each GLB node's extent
and tests the midspan samples against the two CAD surfaces at all three angles.
It also checks the halo feet against the monocoque, the suspension pickups
and wing mounts against their supporting solids, and the sidepods and rear
hardware for intrusions into the diffuser.

| Coordinate | Convention |
| --- | --- |
| CAD | mm; X increases toward the rear, Y across the car, Z up |
| Origin | On the ground below the midpoint of the front axle |
| Web model | metres; each part maps CAD `(x, y, z)` to `(x, z, −y)` |
| Axles | X = 0 and 3,700 mm |
| Tyres | 670 mm diameter; 305 mm front and 405 mm rear widths |

The reference is the shape and packaging in the [Mercedes launch material](https://media.mercedes-benz.it/formula-one-launch-of-the-mercedes-amg-f1-w12-e-performance)
and [Formula 1's discussion of the floor and sidepods](https://formula1.com/en/latest/article/rapid-reaction-mercedes-show-off-new-w12-car-but-what-are-they-hiding-and.1lApDu9S1CO5SASyfhcdwu).
Dimensions, sections, clearances, suspension pickups and surface finishes are
modelling choices. The external components can overlap at attachments. The
whole assembly has not been sealed into one fluid domain. Do not treat the
assembled preview as a meshing-quality check.

## The experiment

Can a saved flow field reduce the cost of evaluating a rear flap edit without
changing the engineering conclusion? The starting point is the same baseline
in each comparison. Both methods solve the full target domain. No region is
frozen. A warm start is useful only if the time saved exceeds the mapping cost
and the resulting **change** in forces agrees with the cold reference.

Both experiments require Docker and `docker pull opencfd/openfoam-default:2406`.
Use a fresh output directory for each run. Keep the cases: they contain the
meshes, numerical settings, logs, fields and force histories.

### Finite wing

On this coarse three-dimensional mesh, reusing the baseline **reduced the
iteration count for both edits**. One serial run per start and angle; times
are observations on a shared eight-CPU host with other jobs active, not
stable speedup estimates. The baseline is assumed to exist already.

| Flap edit | Target cells | Cold → mapped iterations | Cold solve | Mapping + warm solve | Time saved incl. meshing and checks |
| --- | ---: | ---: | ---: | ---: | ---: |
| [+0.5°](results/finite-0.5deg.json) | 66,665 | 197 → 95 | 145.46 s | 4.25 + 72.13 s | 36.0% |
| [+2°](results/finite-2deg.json) | 66,480 | 199 → 107 | 146.89 s | 4.35 + 80.40 s | 32.1% |

For +0.5° the cold and mapped changes in lift coefficient were −0.05670
and −0.05741. For +2° they were −0.07223 and −0.07282. Both showed more
downforce and more drag. The largest difference in predicted downforce gain
was 1.3% **of the change**, not of total load. These comparisons use identical
target mesh hashes and independently reproduced baseline coefficients.

**The velocity fields are not interchangeable.** At +2° the volume-weighted
RMS difference was only 0.026% of inlet speed, yet the peak cell difference
near the wingtip was 143%. The coarse grid and the stopping criterion leave
local flow unresolved. Test tighter tolerances, repeat timings in alternating
order on an idle host, and refine the tip before relying on local pressures.

An initial grid passed `checkMesh` but bridged the slot at +2°. That reversed
the apparent downforce trend. We rejected that grid, refined the gap in all
cases and added an explicit check for two distinct connected wing surfaces.
This is still a pilot, not a grid-convergence study.

```sh
# From research/incremental-cfd, with the same virtual environment active.
# Requires the Rust toolchain for the local Talos Python extension.
uv pip install ../..
python finite_span.py --out build/finite --delta 2
python finite_span.py --out build/half --delta 0.5
python flow_slice.py build/finite build/flow.webp
```

This pilot uses TalosCI's case generator and Docker runner. It takes the
mainplane and flap directly from CadQuery. The solver's temporary triangulation
is in metres. A symmetry plane bisects the span. Endplates, mounts and the rest
of the car are omitted. A moving ground and uniform 45 m/s inlet replace the
environment of the car. The standard mesh preset has prism layers explicitly
disabled for this coarse test. Both revisions use the same background mesh,
far field, wake box and force reference, derived from the baseline.

The driver runs `checkMesh`, copies the unsolved target for a matched pair,
maps baseline volume fields into one copy with `mapFields`, then solves both
with `simpleFoam` (steady incompressible SST). The limit is 600 iterations.
`converged` requires a SIMPLE convergence message and Talos's tail stability
check. A capped run is diagnostic only. The reported force coefficients are
means of the last 50 samples; negative lift is downforce. Wall times include
Docker start/stop for each stage. The two target rows share a single measured
mesh cost. Storage and network transfers are not timed.

`finite-span.json` includes SHA-256 fingerprints for mesh identity and
volume-weighted RMS and peak errors between final cold and mapped target
fields. Velocity differences are normalized by inlet speed. Pressure is
kinematic, so the pressure coefficient difference is `Δp / (0.5 U∞²)`.
These diagnose sensitivity to initialization, not accuracy against a tunnel.

The website plot compares **two cold starts** (baseline vs +2°) at Y = 129.3 mm.
It shows the norm of the velocity vector difference, including remeshing
effects. The plot uses linear interpolation on the exported cut polygons,
white where either case has no fluid and colour saturation above 5 m/s.

### Two-dimensional section

The [Gmsh midspan experiment](simulation/) compares potential-flow
initialization with nearest-cell mapping. The baseline and all four edited
runs failed the shared convergence criterion within 800 iterations. The
[diagnostics](results/section.json) are retained; no timing comparison from
those cases counts as a speedup. A 2D section cannot capture the tip flow,
and its discretization and initialization differ from the finite-span pilot.

Both studies used `opencfd/openfoam-default:2406` (image digest
`sha256:dd5aa20630a55722663bf83ba0cb74870cba130081303e32e3865007fa2aa35a`).

## Rebuild the viewer

```sh
python vehicle.py
cp build/w12/w12.step build/w12/parts.json ../../site/research/w12/
npm ci
npm run model
npm run build
python flow_slice.py build/finite ../../site/research/w12/flow.webp
python -m http.server 8000 --directory ../../site --bind 127.0.0.1
```

Visit `http://127.0.0.1:8000/research/w12/`. The viewer uses a local Three.js
bundle. `npm run model` simplifies the display mesh while preserving named
parts. STEP remains the full CAD assembly. The viewer source and assets are in
[`site/research/w12`](../../site/research/w12/).

### Viewer review

Chromium checks cover loading, assembly isolation and reset, part selection,
framing, explosion, download links, viewport widths from 320 to 1440 px and
the still image with WebGL unavailable. The optimized GLB has 250,102
triangles and passed Khronos validation without warnings or errors.

The separate landing-page design checker reported **GATE: OPEN 34** after
three rounds, with no waivers. Layout findings: `container-edges` (7),
`spill` (7), `edge-left` (2), `one-heading` (2), `flush`, `hero-screen`,
`hero-fold`, `off-grid`, `section-height`, `section-air`, `heading-scale`.
The explorer deliberately uses a full-width stage with a scrolling assembly
sidebar that stacks below the model on mobile. Other findings: `cta` (2),
`copy-headline`, `moment-none`, `no-visual`, `photo-print`, `hidden-content`,
`shader-lint` and `gl-fallback`. The checker treated Three.js's
`#include <common>` as a reserved GLSL identifier. The compiled scene and
the no-WebGL fallback were tested separately; individual GPU driver failures
were not simulated.
