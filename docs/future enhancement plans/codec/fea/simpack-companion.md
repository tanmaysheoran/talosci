# Simpack companion candidate

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/simpack-companion` · **Names to test:** `.spckf`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_simpack_companion.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Treat .spckf role as unverified until documented by the originating Simpack release. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A proven parent relation exposes exactly that parent.

### Reuse and related fixtures

- [Simpack model](../fea/simpack-model.md): Check model identity before associating opaque companion data.

## Local document provider

Implement `fea::fmt_simpack_companion::inspect` against the pinned snapshot. Compare two controlled saves, identify the companion relationship from an approved manifest and expose only validated references or tables.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `release`, `role`, `parent_refs`, `records` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/simpack-companion/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a confirmed record to inspect its owning model.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `fea::fmt_simpack_companion::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A same-stem model without manifest evidence remains unlinked.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/fea/test_fmt_simpack_companion.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
