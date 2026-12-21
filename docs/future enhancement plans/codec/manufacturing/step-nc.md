# STEP-NC machining exchange

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `manufacturing/step-nc` · **Names to test:** `.stpnc`, `.p21`, `.stp`, `.step`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/manufacturing/fmt_step_nc.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require AP238 or other explicitly supported machining FILE_SCHEMA; reject generic Part 21 geometry as toolpaths.
2. **Disambiguate.** Include competing fixtures from [STEP Part 21](../cad/step.md), [Industry Foundation Classes](../cad/ifc.md). Keep ties ambiguous.
3. **Write the positive test first.** Two drilling steps sharing one tool appear in declared order with one tool definition.

### Reuse and related fixtures

- [STEP Part 21](../cad/step.md): Share the Part 21 lexer and schema gate. Keep the application protocol and entity interpretation local.

## Layers and motion

Implement `manufacturing::fmt_step_nc::inspect` against the pinned snapshot. Reuse STEP tokenization and resolve project, workplan, workingstep, feature, tool and explicit trajectory references. Avoid generating motion from process intent.

Keep a record-indexed state sequence. Distinguish declared process intent from explicitly defined positions and preserve continuity breaks, units and coordinate frames. Do not assume a starting pose.

Return `schema`, `workplans`, `workingsteps`, `tools`, `trajectories` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/manufacturing/step-nc/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a workingstep to highlight the referenced tool and any explicit path.

Provide a sequence cursor and synchronized source table. An unknown move or slice is a visible gap. Never expose a device-control action.

Implement `manufacturing::fmt_step_nc::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve machine-specific metadata, exact numbers and instruction order. A simplified path cannot reconstruct the source. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A machining feature without a trajectory is listed without simulated moves.
- **Boundary case:** Verify interrupted sequences do not join across missing data and switching display units leaves the original numeric records unchanged.
- **Integration:** add `tests/integration/formats/manufacturing/test_fmt_step_nc.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
