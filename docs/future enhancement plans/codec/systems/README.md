# Aerodynamics, flight dynamics and systems

[Shared implementation](../README.md) · [Name lookup](../extensions.md) · [Acceptance suite](../verification.md)

## Shared work

1. For aerodynamic models preserve station ordering, left/right convention, reference area, reference chord, explicit units and frame. Distinguish authored sections, mirrored copies and evaluated surfaces. Never pass inspection output into a simulation pipeline automatically.
2. Represent a polar as condition blocks with independent axes, units and missing rows. Bind samples to source rows. Do not join curves across Reynolds number, Mach, surface condition or solver transition. Use the Workbench series payload for polars and trajectories; never force them into lap trace or aero-map artifact schemas.
3. Use static grammars for computational source files. Build named definitions, ports, literal parameter values and typed dependency edges. Never execute MATLAB, Modelica, a VI, callbacks or initialization hooks. Treat a saved plot or generated mesh as a separate source-bound representation.
4. Use shared array readers for MAT and [HDF5](../cfd/hdf5.md) with dialect-specific ordering and alias rules. For `web/src/plugins/index.ts` register diagram, series or assembly capabilities; always allow keyboard navigation of a corresponding table.

Test a mirrored wing, a polar with a failed point, an interrupted time axis, a diagram with repeated local names and a model with a deliberately missing library. Preserve the current `aero.polar` and `aero.map` JSON classification tests.

**References:** [OpenVSP](https://openvsp.org/), [AVL](https://web.mit.edu/drela/Public/web/avl/), [XFOIL](https://web.mit.edu/drela/Public/web/xfoil/), [MAT-file versions](https://www.mathworks.com/help/matlab/import_export/mat-file-versions.html), [Modelica specification](https://specification.modelica.org/).

## Format plans

| Format | Names and candidates | Reader approach |
|---|---|---|
| [OpenVSP 3 model](openvsp.md) | `.vsp3` | Scene graph and geometry |
| [Legacy Vehicle Sketch Pad](openvsp-legacy.md) | `.vsp` | Local document provider |
| [AVL geometry](avl.md) | `.avl` | Static record parser |
| [AVL mass distribution](avl-mass.md) | `.mass` | Static record parser |
| [Airfoil coordinates](airfoil.md) | `.dat` | Time series and tables |
| [XFOIL aerodynamic polar](xfoil-polar.md) | `.polar`, `.dat` | Time series and tables |
| [XFLR5 project](xflr5.md) | `.xfl` | Local document provider |
| [MATLAB MAT data](matlab-mat.md) | `.mat` | Scientific arrays |
| [MATLAB program](matlab-source.md) | `.m` | Static record parser |
| [MATLAB Live Script](matlab-live.md) | `.mlx` | Package directory and members |
| [Simulink SLX](simulink.md) | `.slx` | Package directory and members |
| [Simulink MDL](simulink-legacy.md) | `.mdl` | Static record parser |
| [Modelica source](modelica.md) | `.mo` | Static record parser |
| [Modelica script](modelica-script.md) | `.mos` | Static document records |
| [Dymola trajectory](dymola.md) | `.mat` | Time series and tables |
| [LabVIEW virtual instrument](labview-vi.md) | `.vi` | Local document provider |
| [LabVIEW project](labview-project.md) | `.lvproj` | Snapshot dependency graph |
