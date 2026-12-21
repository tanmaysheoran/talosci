# Wavefront material library

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/mtl` · **Names to test:** `.mtl`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_mtl.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Corroborate newmtl blocks with properties or an OBJ mtllib edge.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two named materials, one Kd 1 0 0, produce two entries and one red swatch.

### Reuse and related fixtures

- [Wavefront OBJ](../cad/obj.md): Share material keys and snapshot-relative texture resolution.

## Static document records

Implement `cad::fmt_mtl::inspect` against the pinned snapshot. Collect Kd, Ks, opacity and map_Kd options per block. Distinguish Tr convention from d and resolve image references without requests to external sites.

Bound token and string lengths, decode with a verified encoding and retain source spans. Treat formulas and file-like values as data. Report unsupported grammar separately from malformed content.

Return `material_names`, `diffuse`, `opacity`, `texture_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/mtl/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Pick swatches and find the faces using each material.

Allow filtering and source selection. Display literal text with escaping and preserve the original download when decoding is incomplete.

Implement `cad::fmt_mtl::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact encoding, comments, line endings and unknown records. Avoid serialization through normalized metadata. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Duplicate names remain distinct records with an ambiguity warning.
- **Boundary case:** Check non-ASCII labels, clipped final records and an active-looking value. No command, expression or URI may execute.
- **Integration:** add `tests/integration/formats/cad/test_fmt_mtl.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
