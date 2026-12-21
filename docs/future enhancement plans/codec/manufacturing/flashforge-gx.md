# FlashForge GX

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `manufacturing/flashforge-gx` · **Names to test:** `.gx`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/manufacturing/fmt_flashforge_gx.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a supported xgcode header and plausible bitmap and instruction offsets.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two valid jobs with different bitmap lengths both start at their declared first command.

### Reuse and related fixtures

- [Text CNC and additive G-code](../manufacturing/gcode.md): Reuse modal interpretation only for instructions of a proven supported dialect.

## Layers and motion

Implement `manufacturing::fmt_flashforge_gx::inspect` against the pinned snapshot. Validate offsets against each other and EOF; avoid fixed thumbnail length assumptions. Decode a bounded bitmap and route the remaining commands through the supported G-code dialect.

Keep a record-indexed state sequence. Distinguish declared process intent from explicitly defined positions and preserve continuity breaks, units and coordinate frames. Do not assume a starting pose.

Return `revision`, `thumbnail_size`, `declared_duration`, `tools`, `instruction_offset` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/manufacturing/flashforge-gx/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch between saved thumbnail and toolpath, comparing reported and parsed extent where available.

Provide a sequence cursor and synchronized source table. An unknown move or slice is a visible gap. Never expose a device-control action.

Implement `manufacturing::fmt_flashforge_gx::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve machine-specific metadata, exact numbers and instruction order. A simplified path cannot reconstruct the source. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An instruction offset inside the bitmap invalidates the path.
- **Boundary case:** Verify interrupted sequences do not join across missing data and switching display units leaves the original numeric records unchanged.
- **Integration:** add `tests/integration/formats/manufacturing/test_fmt_flashforge_gx.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
