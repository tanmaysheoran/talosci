# MakerBot print package

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `manufacturing/makerbot` · **Names to test:** `.makerbot`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/manufacturing/fmt_makerbot.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm a documented MakerBot job package and metadata or toolpath parts.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A two-extruder job exposes two distinct tool filters.

### Reuse and related fixtures

- [Text CNC and additive G-code](../manufacturing/gcode.md): Reuse modal interpretation only for instructions of a proven supported dialect.

## Package directory and members

Implement `manufacturing::fmt_makerbot::inspect` against the pinned snapshot. Read job settings and available thumbnails, then support only proven instruction versions. Preserve recorded duration separately from any path estimate.

Build a validated directory and relationship graph before opening payloads. For archive variants, compare declared and expanded sizes, reject colliding names and check each member against the remaining cumulative budget. Retain unsupported parts as entries.

Return `printer_profile`, `extruders`, `settings`, `thumbnail_count`, `steps` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/manufacturing/makerbot/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select an extruder and inspect supported path segments or saved job settings.

Expose the selected member and its parent document. If a representation is absent, provide the verified member tree and report the exact missing role.

Implement `manufacturing::fmt_makerbot::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact container bytes. Consider the shared ZIP experiment only for verified ZIP inputs after a separate corpus benchmark. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A FlashForge xgcode header never enters this reader.
- **Boundary case:** Add an oversized member and a duplicate normalized path to the archive tests. Both must stop expansion before materialization.
- **Integration:** add `tests/integration/formats/manufacturing/test_fmt_makerbot.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
