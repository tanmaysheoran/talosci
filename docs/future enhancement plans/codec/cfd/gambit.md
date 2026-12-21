# GAMBIT neutral mesh

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/gambit` · **Names to test:** `.neu`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_gambit.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match CONTROL INFO and GAMBIT NEUTRAL FILE sections.
2. **Disambiguate.** Include competing fixtures from [Creo neutral exchange](../native/creo-neutral.md), [Patran neutral packets](../fea/patran-neutral.md), [Femap neutral model](../fea/femap-neutral.md). Keep ties ambiguous.
3. **Write the positive test first.** A single element with two boundary groups exposes two controls.

## Geometry and topology

Implement `cfd::fmt_gambit::inspect` against the pinned snapshot. Read NUMNP/NELEM counts, nodal coordinates, elements, groups and boundary condition records delimited by ENDOFSECTION.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `dimension`, `nodes`, `elements`, `groups`, `boundaries` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/gambit/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a named boundary and inspect its parent faces.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cfd::fmt_gambit::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A Femap neutral packet is excluded.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_gambit.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
