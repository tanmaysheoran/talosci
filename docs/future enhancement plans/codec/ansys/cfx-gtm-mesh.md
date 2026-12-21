# Ansys CFX and TurboGrid .gtm mesh file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/cfx-gtm-mesh` · **Names to test:** `.gtm`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_cfx_gtm_mesh.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match .gtm with pinned binary signatures from TurboGrid and CFX exports (magic unverified). Pin by exporting the same passage at two mesh densities and diffing leading bytes for constant signature and version fields.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed TurboGrid blade-passage export: assert node_count equals TurboGrid mesh statistics after conversion.

## Geometry and topology

Implement `ansys::fmt_cfx_gtm_mesh::inspect` against the pinned snapshot. Optional licensed DPF or cfx5export conversion only after proving support for .gtm, keeping results in the disposable preview cache. Statically record size and magic. Regions and periodicity stay opaque without conversion.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `header_signature`, `byte_size`, `producer`, `node_count`, `region_names` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/cfx-gtm-mesh/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Render the derived mesh in the grid viewer; card otherwise.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `ansys::fmt_cfx_gtm_mesh::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Truncated gtm: conversion fails, error captured, raw stored.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_cfx_gtm_mesh.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
