# Ansys Autodyn model and save file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/autodyn-model` · **Names to test:** `.ad`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_autodyn_model.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match .ad; reject AsciiDoc text. Pin the binary signature from licensed saves (unverified); cycle-suffixed save naming such as ident_cycle.ad is observed but unverified. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed Autodyn tutorial save: assert header_signature is pinned and cycle_number is parsed from the name.

## Local document provider

Implement `ansys::fmt_autodyn_model::inspect` against the pinned snapshot. Record magic, size and cycle suffix; link companion history and print outputs with verified run identity. Never launch Autodyn or restart it. Parts, materials, Euler grids and states stay opaque; preview needs user-committed exports.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `header_signature`, `byte_size`, `cycle_number`, `linked_outputs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/autodyn-model/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a card and arrange cycle saves on a timeline.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_autodyn_model::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** AsciiDoc .ad: routed to text.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_autodyn_model.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
