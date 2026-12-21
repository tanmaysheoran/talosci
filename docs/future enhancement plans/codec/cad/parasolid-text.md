# Parasolid text transmit

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/parasolid-text` · **Names to test:** `.x_t`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_parasolid_text.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate a transmit header and version with a documented Parasolid reader. Avoid matching arbitrary text containing a kernel name.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Export two disjoint blocks as one part and verify two bodies after translation.

## Local document provider

Implement `cad::fmt_parasolid_text::inspect` against the pinned snapshot. Read available product and schema attributes, then import bodies via an approved Parasolid translator. Request tessellation and part placements; keep analytic data distinct from display triangles.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `transmit_version`, `bodies`, `faces`, `units`, `instances` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/parasolid-text/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Isolate bodies and inspect analytic face type when the provider supplies it.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `cad::fmt_parasolid_text::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A future transmit version returns version evidence without invented faces.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/cad/test_fmt_parasolid_text.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
