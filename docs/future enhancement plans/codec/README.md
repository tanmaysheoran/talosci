# Engineering formats: shared implementation plan

Proposed 2026-12-21 · [All enhancements](../README.md) · [Look up a filename](extensions.md) · [Current architecture](../../ARCHITECTURE.yaml)

An engineer should be able to version a file offline, inspect it at an immutable revision, and open the appropriate interactive view. A missing CAD installation must never prevent restoring a snapshot.

**Taking one task:** find a name in the [index](extensions.md), read its family guide and open the format file. The proposal has 325 plans covering 368 suffixes, filenames and patterns. Thirty names have multiple interpretations. A reuse link identifies code or fixtures to share; it does not require shipping the other reader first. For what works today, consult the [formats handbook](../../../docs-site/src/content/docs/reference/formats.md).

| Family | What its guide owns |
|---|---|
| [CAD exchange](cad/README.md) | Interchange geometry, scenes, drawings, BIM, scans, triangulated assets |
| [Native design](native/README.md) | SolidWorks, NX, Creo, CATIA, Inventor, FreeCAD, design applications |
| [Ansys](ansys/README.md) | Workbench, Mechanical, Fluent, CFX, electronics, LS-DYNA and related tools |
| [FEA and dynamics](fea/README.md) | Structural models, solver inputs, results, restart files and motion studies |
| [CFD and meshing](cfd/README.md) | Cases, grids, scientific containers and visualization datasets |
| [Aero and systems](systems/README.md) | Aircraft geometry, aerodynamic data, numerical and system models |
| [Manufacturing](manufacturing/README.md) | Additive packages, layers, toolpaths and machining plans |
| [Electronics and optics](adjacent/README.md) | Board and circuit design, fabrication and optical models |

## Decisions and boundaries

Each format owns a stable inspection ID, aliases, recognition evidence, supported versions, a reader, metadata, preview mapping, tests and storage eligibility. Add an alias to that module when a vendor renames a suffix; add a version branch with old fixtures when the grammar changes. Split different roles such as a part, an assembly and a drawing. Share primitives for archives, indexed geometry, arrays and rendering. Keep the byte decoder selectable solely from the stored layout.

For example, a `.3mf` build and a `.FCStd` design have different entry points, units and references. They can share a ZIP reader and eventually a reversible ZIP layout. A SolidWorks assembly needs its own occurrence and configuration logic even if its only storage path is `raw-cdc`. Flattening any of these into a triangle mesh would discard editable and vendor-specific data.

**Scope:** identification, byte-exact storage, metadata, CLI inspection, interactive Workbench previews and degraded states. Leave revision comparisons, editing, running solvers, lock protocols and dependency-aware checkout to separate work. Keep the current CLI, plugins, offline behavior, historical identifiers and layouts readable.

## Build order and handoffs

These are proposals. Names in the “current” column exist today. New module names, thresholds, endpoints and JSON shapes below are design choices to test.

| Step | Current entry points | Deliverable and stopping condition |
|---|---|---|
| C1 · establish baseline | `crates/talos-core/src/objects/mod.rs` → `ArtifactKind::classify`, `Artifact::new`; `crates/talos-core/tests/engineering_formats.rs` | Capture prior kind, ID, media type, merge decision, layout and restored hash for each existing fixture. Include a generic text and a generic binary survivor. No writes to real repositories. |
| C2 · register modules | `crates/talos-core/src/lib.rs`, `crates/talos-core/src/repo/storage/read.rs` → `TalosRepo::snapshot_tree`, `get_artifact`, `load_layout` | Implement the [reader contract](inspection.md) with one Rust registry and bounded input access. First ship an STL adapter using existing decoding, an unknown input and an ambiguous `.dat`. Demonstrate parity without vendor software. |
| C3 · expose inspection | `crates/talos-py/src/storage.rs`, `python/talos_ci/vcs.py`, `python/talos_ci/cli/main.py`, `python/talos_ci/server/app.py` | Add the shared read-only API, optional local provider protocol, authorization, cache and CLI. Open the same old revision through CLI and HTTP; compare reports. |
| C4 · render the result | `web/src/viewers/files/FileTab.tsx`, `web/src/core/api.ts`, `web/src/core/registry.ts`, `web/src/plugins/index.ts` | Load the small descriptor before fetching original bytes. Support one interactive mesh and a partial report. Preserve legacy viewers and the static demo. Add the other payload types when the first consuming format lands. |
| C5 · implement individual plans | Family guides below this directory | Select a leaf, implement its smallest documented dialect, and run [the acceptance suite](verification.md). Add readers independently. Prioritize STEP, SolidWorks part → assembly → drawing, Workbench and Fluent mesh → case → data to prove all three workflows. |
| C6 · evaluate encodings | `crates/talos-core/src/mesh/encode.rs` → `encode_file`; `crates/talos-core/src/cas/layout.rs` → `LayoutBody` | Use [storage gates](storage.md) only when a leaf proposes a measured gain. A passed inspection suite can ship with existing storage. Land readers before enabling writers. |

Let one change own C2–C4 registry and wire contracts. Once they exist, independent modules can supply descriptors, examples and adapter tests without duplicating routes, CLI commands or suffix maps. Have one integration change resolve competing probes using [the index](extensions.md).

### Short paths through the catalog

| Goal | Suggested sequence | End-to-end proof |
|---|---|---|
| Native CAD review | [Part](native/solidworks-part.md) → [assembly](native/solidworks-assembly.md) → [drawing](native/solidworks-drawing.md) | Select a configuration, locate two placements and open the applicable sheet. Remove the reader and restore the original project offline. |
| Workbench structural study | [Project](ansys/workbench-project.md) → [Mechanical](ansys/mechanical-database.md) → [solver input](ansys/mechanical-solver-input.md) → [structural result](ansys/mapdl-structural-results.md) → [archive](ansys/workbench-project-archive.md) | Pick a design point and identify a displacement on a known node. The archive and directory forms agree on the selected job. |
| Fluent review | [Mesh](ansys/fluent-mesh-hdf5.md) → [case](ansys/fluent-case-hdf5.md) → [data](ansys/fluent-data-hdf5.md) → [legacy data](ansys/fluent-data.md) | Select a wall and field. A solution with different zone connectivity must fail the join, even if the filename matches. |
| Open formats without commercial software | [Gmsh](cfd/gmsh-mesh.md) → [VTU](cfd/vtu.md) → [collection](cfd/pvd.md) | Inspect a tagged mesh and switch between saved timesteps without loading the entire collection. |

## Relationship to the backlog

The [original entries](../../FUTURE_ENHANCEMENTS.md) retain their status and acceptance criteria. A leaf ID is local to this plan set. Link work back to its existing proposal where applicable:

- **P3-07** consumes stable part/mesh mappings for future geometry and bill-of-material comparisons. **P3-09** owns advanced inspection tools and saved viewpoints. Basic orbit, pick, hide, zoom and selectors belong here.
- **P3-10** can reuse read-only reference reports. Workspace rewrites, recursive hydration and locking remain outside these readers. Preserve **P3-08** lock compatibility.
- **P4-12** covers [STEP](cad/step.md); **P4-13** covers [3MF](manufacturing/3mf.md) and [FreeCAD](native/freecad.md); **P4-14** covers [OBJ](cad/obj.md), [PLY](cad/ply.md) and [GLB](cad/glb.md). Each has a separate benchmark gate.

## Maintenance

When adding a format, add its file and family link, record every alias and ambiguity in the lookup index, and supply at least one realistic positive oracle and one harmful or misleading input. Document the reader's actual version range with its fixtures. Keep proposed work linked from the architecture registry separately from the shipped flows.
