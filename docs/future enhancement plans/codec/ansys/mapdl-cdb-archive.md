# Mechanical APDL CDWRITE coded database archive

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mapdl-cdb-archive` · **Names to test:** `.cdb`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mapdl_cdb_archive.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Scan up to 200 lines inside the probe limit for /PREP7, ET, NBLOCK or EBLOCK commands and Fortran format lines such as (3i9,6e21.13e3); record blocked versus unblocked (plain N and E) form.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Hand-authored cube: 8 nodes, one SOLID185 EBLOCK record, CMBLOCK TOP with 4 nodes: assert node_count=8, element_count=1, component_names=[TOP].

## Static record parser

Implement `ansys::fmt_mapdl_cdb_archive::inspect` against the pinned snapshot. Parse NBLOCK using its declared format until N,R5.3,LOC,-1; parse EBLOCK solid records (material, type, real, section, esys, birth/death, solid-model ref, shape, node count, reserved value, element id, nodes) until -1; read ET, MPDATA, SECTYPE and CMBLOCK ranges where a negative value closes a range. Optional cross-check oracle: ansys-mapdl-reader Archive. Never execute commands.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `ansys_release`, `cdb_form`, `node_count`, `element_count`, `element_types`, `material_ids`, `component_names`, `bounding_box` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mapdl-cdb-archive/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Render exterior faces as a surface mesh colored by material or element type; toggle CMBLOCK components on and off.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `ansys::fmt_mapdl_cdb_archive::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** NBLOCK truncated mid-record: reject that block with its line number and keep raw bytes.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mapdl_cdb_archive.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
