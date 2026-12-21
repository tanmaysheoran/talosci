# LabVIEW virtual instrument

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `systems/labview-vi` · **Names to test:** `.vi`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/systems/fmt_labview_vi.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a version-compatible VI inventory and permissions.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A two-input and one-output VI shows three typed pins.

## Local document provider

Implement `systems::fmt_labview_vi::inspect` against the pinned snapshot. Read public connector pane, terminal types, saved front-panel image and subVI references through a permitted passive report. Respect protected diagrams; never run the VI.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `release`, `terminals`, `subvis`, `panel_available` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/systems/labview-vi/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select connector terminals or navigate permitted subVI links.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `systems::fmt_labview_vi::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A protected diagram stays unavailable.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/systems/test_fmt_labview_vi.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
