# Gmsh geometry script

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/gmsh-source` · **Names to test:** `.geo`, `.geo_unrolled`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_gmsh_source.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Look for Gmsh Point, Line, Curve Loop, Physical or SetFactory statements. Exclude EnSight geometry.
2. **Disambiguate.** Include competing fixtures from [EnSight geometry](../cfd/ensight-geometry.md). Keep ties ambiguous.
3. **Write the positive test first.** Three lines defining a closed loop form one inspectable outline.

### Reuse and related fixtures

- [Gmsh MSH](../cfd/gmsh-mesh.md): Interpret physical tags only from a verified related mesh.

## Static record parser

Implement `cfd::fmt_gmsh_source::inspect` against the pinned snapshot. Parse literal definitions, tags and physical groups into a static graph. Permit only bounded literal coordinates and references, with no execution, includes or meshing.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `points`, `curves`, `physical_groups`, `unsupported_statements` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/gmsh-source/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a physical group to highlight its literal curves and points.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `cfd::fmt_gmsh_source::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Procedural For loops remain unevaluated.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_gmsh_source.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
