# OpenFOAM polyMesh

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/openfoam-mesh` · **Names to test:** `points`, `faces`, `owner`, `neighbour`, `boundary`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_openfoam_mesh.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a polyMesh path and corresponding role headers. Test compressed siblings separately.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** One hexahedron has six boundary faces, one owner cell and no internal neighbours.

### Reuse and related fixtures

- [OpenFOAM case and marker](../cfd/openfoam-case.md): Use the same case root and regional time lookup. Permit a standalone file to return partial metadata.

## Geometry and topology

Implement `cfd::fmt_openfoam_mesh::inspect` against the pinned snapshot. Reuse the current polymesh parser where supported. Read arch for endianness and label/scalar size. Validate point indices, owner and internal neighbour lengths and patch startFace/nFaces ranges. Resolve each role at its snapshot path.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `points`, `faces`, `cells`, `internal_faces`, `patches`, `architecture` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/openfoam-mesh/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Isolate patches and inspect an owner cell with its faces.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cfd::fmt_openfoam_mesh::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Preserve opt-in `polymesh-delta-v1` directory handling, base dependencies, individual raw fallback and `polymesh_vcs` regression coverage. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An overlapping boundary interval blocks patch display.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_openfoam_mesh.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
