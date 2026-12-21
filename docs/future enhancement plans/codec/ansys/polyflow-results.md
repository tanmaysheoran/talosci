# Ansys Polyflow results file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/polyflow-results` · **Names to test:** `.res`, `res*`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_polyflow_results.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Distinguish from CFX .res using pinned signatures from licensed Polyflow and CFX runs (Polyflow encoding unverified). Corroborate with a project-associated Polyflow .dat and the Polyflow listing file in the same folder. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Include competing fixtures from [Ansys CFX results file](../ansys/cfx-results.md), [Abaqus restart data](../fea/abaqus-restart.md), [Adams result channels](../fea/adams-results.md). Keep ties ambiguous.
3. **Write the positive test first.** Licensed tutorial result: assert header_signature is pinned and differs from the CFX pinned signature.

### Reuse and related fixtures

- [Ansys Polyflow data file](../ansys/polyflow-data.md): Bind the task and linked files to the same design point; corroborate file roles against the project records.

## Indexed result reader

Implement `ansys::fmt_polyflow_results::inspect` against the pinned snapshot. Record the validated header signature; link the project-associated .dat and .msh. CFD-Post batch export needs a session script and stays out of scope; DPF support for Polyflow is unverified. Parse only after format proof.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `header_signature`, `byte_size`, `polyflow_release`, `linked_data`, `owner_verified` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/polyflow-results/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Navigate the associated mesh and case. Offer field selection only for a reviewed, source-bound result export with matching mesh, units and time.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `ansys::fmt_polyflow_results::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** CFX .res: routed to cfx-results.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_polyflow_results.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
