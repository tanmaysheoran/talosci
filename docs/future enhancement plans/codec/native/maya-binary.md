# Maya binary

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/maya-binary` · **Names to test:** `.mb`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_maya_binary.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate Maya binary identification with a compatible reader.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two namespaces containing cube1 remain distinguishable.

### Reuse and related fixtures

- [Maya ASCII](../native/maya-ascii.md): Project both scene encodings into the same static DAG model.

## Local document provider

Implement `native::fmt_maya_binary::inspect` against the pinned snapshot. Obtain a static DAG and saved mesh export from an approved translator. Preserve frame rate, referenced namespaces and declared linear units.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `version`, `namespaces`, `meshes`, `frame_rate`, `units` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/maya-binary/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a namespace to isolate referenced objects.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_maya_binary::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unknown plugin node leaves a labeled gap.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_maya_binary.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
