# SOLIDWORKS part template

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/solidworks-part-template` · **Names to test:** `.prtdot`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_solidworks_part_template.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm a part template from its document class and export provenance.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A metric template with three planes lists three references despite having zero bodies.

### Reuse and related fixtures

- [SOLIDWORKS part](../native/solidworks-part.md): Share the Document Manager capability check and configuration keys. Test the requested document type independently.

## Local document provider

Implement `native::fmt_solidworks_part_template::inspect` against the pinned snapshot. Extract unit system, custom defaults, reference planes and material defaults from a read-only template report. Never instantiate a part to probe it.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `unit_system`, `planes`, `defaults`, `material` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/solidworks-part-template/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select datum planes and inspect inherited defaults in a property table.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_solidworks_part_template::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unavailable material database leaves a literal material reference.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_solidworks_part_template.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
