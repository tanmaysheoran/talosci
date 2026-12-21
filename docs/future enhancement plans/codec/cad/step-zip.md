# Compressed STEP

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/step-zip` · **Names to test:** `.stpz`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_step_zip.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check ZIP framing first. Recognize gzip/zlib as compatibility inputs only after validating expanded Part 21 content.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Compress the STEP plate as ZIP and gzip: same dimensions, distinct source hashes.

### Reuse and related fixtures

- [STEP Part 21](../cad/step.md): Share the Part 21 lexer and schema gate. Keep the application protocol and entity interpretation local.

## Package directory and members

Implement `cad::fmt_step_zip::inspect` against the pinned snapshot. Require a single exchange member for this profile. Accept documented root naming variants; route the inner bytes through the STEP schema probe with a virtual source ID.

Build a validated directory and relationship graph before opening payloads. For archive variants, compare declared and expanded sizes, reject colliding names and check each member against the remaining cumulative budget. Retain unsupported parts as entries.

Return `compression`, `member`, `expanded_bytes`, `schema`, `products` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/step-zip/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Open the inner assembly and expose compression and member provenance alongside the part selector.

Expose the selected member and its parent document. If a representation is absent, provide the verified member tree and report the exact missing role.

Implement `cad::fmt_step_zip::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact container bytes. Consider the shared ZIP experiment only for verified ZIP inputs after a separate corpus benchmark. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Two unrelated root models produce ambiguity, never first-member selection.
- **Boundary case:** Add an oversized member and a duplicate normalized path to the archive tests. Both must stop expansion before materialization.
- **Integration:** add `tests/integration/formats/cad/test_fmt_step_zip.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
