# Ansys ICEM CFD hexa blocking file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/icem-blocking` · **Names to test:** `.blk`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_icem_blocking.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Expect text blocking topology (grammar unverified); prove on a licensed hexa blocking save by pinning header and record syntax; reject binary and unrelated .blk files. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Include competing fixtures from [Nastran bulk data](../fea/nastran-bulk.md). Keep ties ambiguous.
3. **Write the positive test first.** Licensed single-block box: assert block_count=1 and vertex_count=8 once the grammar is pinned.

### Reuse and related fixtures

- [Ansys ICEM CFD tetin geometry](../ansys/icem-tetin-geometry.md): Keep the source family names for matching verified geometry and solver regions.

## Geometry and topology

Implement `ansys::fmt_icem_blocking::inspect` against the pinned snapshot. After pinning the grammar, count vertices, edges and blocks and read vertex coordinates; link the project-associated .tin. Before that, store bytes with line count and first-line signature. Edge meshing laws and associations stay unparsed initially.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `icem_release`, `vertex_count`, `edge_count`, `block_count`, `linked_geometry` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/icem-blocking/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Draw block edges as wireframe over the linked tetin geometry.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `ansys::fmt_icem_blocking::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Binary file named .blk: grammar probe fails, unclaimed.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_icem_blocking.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
