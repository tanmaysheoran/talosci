# Siemens NX part or assembly

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/nx-part` · **Names to test:** `.prt`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_nx_part.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require NX translator recognition. Compete with Creo, legacy CAD and solver .prt files.
2. **Disambiguate.** Include competing fixtures from [Creo Parametric part](../native/creo-part.md), [Abaqus part and assembly records](../fea/abaqus-part.md). Keep ties ambiguous.
3. **Write the positive test first.** Two occurrences of the same prototype expose one definition and two paths.

### Reuse and related fixtures

- [JT product visualization](../cad/jt.md): Accept a JT representation only when the requested arrangement and source identity match.
- [SOLIDWORKS assembly](../native/solidworks-assembly.md): Reuse occurrence-path, suppression and transform contracts across native product structures.

## Local document provider

Implement `native::fmt_nx_part::inspect` against the pinned snapshot. Read prototype and occurrence tags, reference sets, arrangements and part units from a passive NX-compatible provider. Associate a JT companion only by proven relation.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `release`, `units`, `arrangements`, `prototype_count`, `occurrences` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/nx-part/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select an arrangement and inspect transformed prototype instances.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_nx_part::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A Creo part renamed .prt must not trigger NX geometry.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_nx_part.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
