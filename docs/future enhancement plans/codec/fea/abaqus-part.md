# Abaqus part and assembly records

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/abaqus-part` · **Names to test:** `.prt`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_abaqus_part.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require an Abaqus job inventory explicitly identifying a part file, excluding CAD .prt inputs.
2. **Disambiguate.** Include competing fixtures from [Siemens NX part or assembly](../native/nx-part.md), [Creo Parametric part](../native/creo-part.md). Keep ties ambiguous.
3. **Write the positive test first.** Two part ranges map local labels to different instances.

### Reuse and related fixtures

- [Abaqus input deck](../fea/abaqus-input.md): Share scoped entity labels and job references. Keyword commonality alone cannot identify a writer.

## Local document provider

Implement `fea::fmt_abaqus_part::inspect` against the pinned snapshot. Use verified process output metadata or a bound assembly listing to relate instance and label numbering; keep unknown release data opaque.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `job`, `instances`, `label_ranges` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/abaqus-part/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter part instances and inspect associated result labels.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `fea::fmt_abaqus_part::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An NX model in the job directory is never claimed by proximity.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/fea/test_fmt_abaqus_part.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
