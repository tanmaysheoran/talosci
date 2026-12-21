# Ansys ICEM CFD family boundary conditions file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/icem-boundary-conditions` · **Names to test:** `.fbc`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_icem_boundary_conditions.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Expect text mapping families to solver boundary types (grammar unverified); pin via two licensed saves with different boundary assignments and diff them; require a project-associated .uns or .tin sibling before claiming.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed save assigning INLET as velocity inlet: assert boundary_types maps INLET to velocity inlet.

### Reuse and related fixtures

- [Ansys ICEM CFD tetin geometry](../ansys/icem-tetin-geometry.md): Keep the source family names for matching verified geometry and solver regions.

## Static document records

Implement `ansys::fmt_icem_boundary_conditions::inspect` against the pinned snapshot. After pinning the grammar, extract family names, boundary types and solver-specific parameters; link families to .tin and .uns names. Otherwise store text with line count. Never apply values to a solver.

Bound token and string lengths, decode with a verified encoding and retain source spans. Treat formulas and file-like values as data. Report unsupported grammar separately from malformed content.

Return `family_names`, `boundary_types`, `solver_target`, `linked_files` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/icem-boundary-conditions/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a table of families with boundary types, highlighting families absent from linked geometry.

Allow filtering and source selection. Display literal text with escaping and preserve the original download when decoding is incomplete.

Implement `ansys::fmt_icem_boundary_conditions::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact encoding, comments, line endings and unknown records. Avoid serialization through normalized metadata. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Non-UTF-8 garbage: classified binary, unclaimed.
- **Boundary case:** Check non-ASCII labels, clipped final records and an active-looking value. No command, expression or URI may execute.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_icem_boundary_conditions.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
