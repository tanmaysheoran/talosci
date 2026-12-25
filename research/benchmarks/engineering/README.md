# Engineering file qualification

The [source manifest](sources.json) pins 38 public files totaling 55,634,222 bytes. It records attribution, upstream links, license evidence, byte counts and SHA-256 digests. Check the upstream terms before acquiring or redistributing a file. The repository contains the measurements and source references only.

## Repeat the offline checks

Build the [development environment](../../../docs-site/src/content/docs/development/local-setup.md) with the current native bindings. Save each original from its `url` under the exact `path` in the manifest in a separate directory. Leave ZIP, HDF5 and compressed Blender files intact. None of the checks needs to launch a design tool or run scene commands.

```sh
export TALOS_ADAPTIVE_FIXTURES=/path/to/originals
export TALOS_SCENE_FIXTURES="$TALOS_ADAPTIVE_FIXTURES"
export TALOS_MAYA_ASCII_SAMPLE="$TALOS_ADAPTIVE_FIXTURES/ColorTestStandardSurface.ma"
export TALOS_MAYA_BINARY_SAMPLE="$TALOS_ADAPTIVE_FIXTURES/rig.layout.mb"
export HDF5_PLUGIN_PRELOAD=::
python -m unittest -v research.benchmarks.engineering.test_corpus
cargo test -p talos-core --lib --test adaptive_storage --test format_inspection real_ -- --ignored --nocapture
cargo test -p talos-core --test design_mesh -- --ignored
```

The Python test stages copies in two fresh offline repositories. It commits a baseline, adds all originals, returns to the baseline, checks that the files disappeared, checks out the full snapshot and compares the bytes on disk and in direct reads. It verifies the reader identifiers, equality of the two trees and clean repository checks. Without the environment variable, only the manifest check runs.

The [paired history benchmark](../adaptive_history/README.md) measures retained frames and layouts over five revisions. A single-file win here cannot qualify a storage default. Two of the three histories missed the 10% threshold. Adaptive writes remain opt-in.

## Check the wing silhouette

The [screen-space check](results/wing-screen-space.json) uses the separate wing identified in [the geometry report](results/progressive-wing.json). With that original, the rebuilt bindings, NumPy and SciPy on Linux, run:

```sh
python -m research.benchmarks.engineering.wing_screen_space /path/to/08_fsae_rear_wing_1m_48mb.stl
```

Both projections fit the source bounds into 90% of a 1280 × 720 frame. The check compares four samples per pixel against the full STL. At 50,000 triangles, the plan view matched every sample. The oblique view gained one sample in a single pixel, with a maximum sampled contour distance of 0.5 px. At 250,000 triangles both views matched every sample. These measurements cover the silhouettes at those two scales. They cannot establish a continuous error bound or detect hidden changes.

## What was measured

These observations come from separate release builds and independent checks. They cover the named files and operations. The [support table](../../../docs-site/src/content/docs/modelling/models-and-formats.md#review-a-saved-engineering-scene) describes current capabilities.

- **Restoration and identification.** [Default and adaptive storage](results/offline-restoration.json) restored all 38 files. Three layout IDs changed, with identical artifact IDs and trees. A previous client restored all 38 from an isolated copy of the closed adaptive repository, although it could not query the new configuration key. The inspector confirmed 12 files, returned partial information for 11 and had no registered reader for 15, including supporting assets. All ten filename controls passed, including a renamed binary STL and a Fluent result named as a case.
- **Geometry.** The [996,996-triangle wing](results/progressive-wing.json) is a separate local fixture, identified by digest. After welding equal positions, the 50,000-, 250,000- and full-triangle surfaces each had two components, Euler characteristic four, no boundary edges and no nonmanifold edges. Stored preview builds took 4.26, 3.50 and 0.26 seconds respectively. Standalone builds took 9.84, 8.15 and 3.63 seconds. These single-host timings include contention. The report gives sampled surface-distance bounds; the largest source-to-preview sample at 50,000 faces was 0.657 source units.
- **STEP.** In the [two-part color check](results/step-appearance.json), the 12 red cube triangles and 200 blue cylinder triangles kept their declared RGB8 colors through both HTTP encodings. Each of nine same-size, single-byte cache changes caused regeneration and exact recovery.
- **Design files.** The [scene checks](results/scene-oracles.json) verified 12 Maya plane assignments and 12 strip face assignments, four Blender cube placements and colors, the 176 outward CDB triangles and the exact 256 × 256 Fusion PNG. A gzip Blender cube rendered without an independent placement reference. Missing companions and unsupported inputs returned explicit errors.
- **Simulation.** All 229,584 triangle samples, including missing values, matched independent HDF5 reads. In the 2D room, temperature, static pressure and velocity U and V each matched their source cells on 8,676 triangles. In 3D, face and owner-cell pressures differed on 1,150 of 24,360 triangles. For each velocity component (U, V and W), the boundary records covered 13,252 triangles with stored zeros and left 11,108 without data. The API returned `null` on all 11,108 uncovered triangles. All 24,360 owner-cell samples per component were zero. This case tests sparse coverage; the room tests signed velocities. The inch-declared elbow mesh kept its coordinates and unit; the unlabelled case reported an unknown length unit.
- **Frames.** Both downloaded result files had one frame. The [controlled second frame](results/fluent-frames.json) changed only cell 510 from 283.1501159667969 K to 300.25 K. Exactly its two triangles changed. The first frame retained temperature, pressure and both velocity components. All 78,084 samples across the original and edited responses matched the independent reader. Two independently solver-written frames still need qualification.
- **Live Workbench.** [Offline Chromium](results/live-workbench.json) exercised two progressive STLs, the STEP assembly and 15 scene cases. These included the same embedded GLB texture loaded directly and through a Maya binary companion, part selection, temperature and velocity legends, and six rejected links with the source download retained.

The [release gates](../../../docs/future%20enhancement%20plans/4-enhanchment-plans/verification.md) apply separately to storage, geometry, appearance and simulation. Cross-format encodings, unsupported vendor versions, result deformation and changing mesh topology remain outside these measurements.
