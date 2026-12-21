# Polydata session

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/polyflow-session` · **Names to test:** `.ses`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_polyflow_session.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require the Polydata session role and documented text records. Exclude Patran sessions.
2. **Disambiguate.** Include competing fixtures from [Patran session](../fea/patran-session.md). Keep ties ambiguous.
3. **Write the positive test first.** Two setup operations on different meshes expose two references.

### Reuse and related fixtures

- [Ansys Polyflow data file](../ansys/polyflow-data.md): Bind the task and linked files to the same design point; corroborate file roles against the project records.

## Static document records

Implement `ansys::fmt_polyflow_session::inspect` against the pinned snapshot. Extract literal task selections and file references from verified records in order, without replaying any operation.

Bound token and string lengths, decode with a verified encoding and retain source spans. Treat formulas and file-like values as data. Report unsupported grammar separately from malformed content.

Return `tasks`, `operations`, `input_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/polyflow-session/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a task to inspect its associated input references.

Allow filtering and source selection. Display literal text with escaping and preserve the original download when decoding is incomplete.

Implement `ansys::fmt_polyflow_session::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact encoding, comments, line endings and unknown records. Avoid serialization through normalized metadata. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A Patran session does not match.
- **Boundary case:** Check non-ASCII labels, clipped final records and an active-looking value. No command, expression or URI may execute.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_polyflow_session.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
