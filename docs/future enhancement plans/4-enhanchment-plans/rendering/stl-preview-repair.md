# Preserving STL surfaces

[Rendering](README.md) · [Fixtures](../benchmarks-and-fixtures.md)

Exercise `mesh::preview::decode_preview` on the same raw and optimized bytes. Join only truly coincident positions for adjacency. Keep render-vertex splits for shading and attributes. Preserve exact geometry under budget. Above budget, contract existing edges only when the surrounding triangle fan stays valid. Reject inversions, new duplicate faces, disconnected sheet joins and damage to boundary loops. If reduction stalls, prefer a safe level or a bounded refusal to missing faces.

Test a thin wing, an open duct, two nearly touching shells, a tetrahedron, a hard edge, non-finite data and a colored STL. Measure edge incidence before and after every level. Test display normals separately from connectivity. No automatic hole filling. Preserve the distinction between original analysis and displayed counts.

Review the STEP tessellation path for dropped records and the static exporter for coordinate rounding. Check the exact demo revision IDs before regenerating assets.
