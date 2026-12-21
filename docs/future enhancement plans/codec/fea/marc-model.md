# Marc Mentat database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/marc-model` · **Names to test:** `.mud`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_marc_model.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm Mentat database type and release.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two bodies and a contact pair expose both participants.

### Reuse and related fixtures

- [Marc binary post file](../fea/marc-binary.md): Use a common entity and increment catalog after checking encoding-specific records.

## Local document provider

Implement `fea::fmt_marc_model::inspect` against the pinned snapshot. Use a local approved export to enumerate sets, material assignments, contact bodies and load cases. Map mesh labels to model entities.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `sets`, `materials`, `contact_bodies`, `load_cases` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/marc-model/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select contact pairs and inspect assigned sets.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `fea::fmt_marc_model::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing body disables only that pair.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/fea/test_fmt_marc_model.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
