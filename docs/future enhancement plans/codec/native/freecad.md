# FreeCAD document

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/freecad` · **Names to test:** `.FCStd`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_freecad.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a ZIP directory with Document.xml and compatible FreeCAD document structure.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A box and a translated link share one BREP, yield two occurrences and trigger no feature recompute.

## Package directory and members

Implement `native::fmt_freecad::inspect` against the pinned snapshot. Stream Objects and ObjectData, link internal names to labels, Placement and shape members. Resolve App::Link instances. Use optional OpenCASCADE BREP reading for stored shapes; disable recompute, macros and scripted objects. Read GuiDocument.xml visibility and packaged thumbnail only when valid.

Build a validated directory and relationship graph before opening payloads. For archive variants, compare declared and expanded sizes, reject colliding names and check each member against the remaining cumulative budget. Retain unsupported parts as entries.

Return `schema`, `objects`, `links`, `placements`, `shape_members`, `visibility` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/freecad/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Expand the object tree, isolate a stored shape and show link transforms; identify objects with no cached geometry.

Expose the selected member and its parent document. If a representation is absent, provide the verified member tree and report the exact missing role.

Implement `native::fmt_freecad::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Start with `raw-cdc`. Evaluate **P4-13** on an edited Document.xml with unchanged BREP members, including a recompressed, ineligible stream. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A scripted object referencing a missing BREP remains listed without executing code.
- **Boundary case:** Add an oversized member and a duplicate normalized path to the archive tests. Both must stop expansion before materialization.
- **Integration:** add `tests/integration/formats/native/test_fmt_freecad.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
