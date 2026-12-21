# SketchUp model and backup

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/sketchup` · **Names to test:** `.skp`, `.skb`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_sketchup.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Verify SketchUp model version with the approved C API; treat .skb as a backup role.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** An inch cube measures 25.4 mm after conversion, including in the backup.

## Local document provider

Implement `native::fmt_sketchup::inspect` against the pinned snapshot. Traverse groups, component definitions, faces with inner loops, transformations, tags and scenes. Preserve the native inch convention and per-face orientation.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `version`, `backup`, `definitions`, `tags`, `scenes` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/sketchup/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch saved scenes and inspect selected component axes.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_sketchup::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A backup must never replace its sibling model.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_sketchup.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
