# AVS unstructured cell data

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/avs-ucd` · **Names to test:** `.ucd`, `.inp`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_avs_ucd.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check count header and coherent node and cell records; distinguish keyword decks.
2. **Disambiguate.** Include competing fixtures from [Mechanical APDL input command file](../ansys/mapdl-input-deck.md), [Abaqus input deck](../fea/abaqus-input.md), [CalculiX input](../fea/calculix-deck.md). Keep ties ambiguous.
3. **Write the positive test first.** A tetrahedral cell with arbitrary node labels has four exterior faces.

## Geometry and topology

Implement `cfd::fmt_avs_ucd::inspect` against the pinned snapshot. Index node and cell labels, materials and element type names. Verify per-node and per-cell data descriptors before joining fields.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `nodes`, `cells`, `materials`, `node_fields`, `cell_fields` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/avs-ucd/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a material or field and pick source cells.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cfd::fmt_avs_ucd::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Unknown cell types retain labels without generated topology.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_avs_ucd.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
