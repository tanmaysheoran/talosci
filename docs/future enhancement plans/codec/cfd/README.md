# CFD, case files, grids and scientific data

[Shared implementation](../README.md) · [Name lookup](../extensions.md) · [Acceptance suite](../verification.md)

## Shared work

1. Preserve current VTK, UGRID, CGNS, STAR-CCM+, Fluent, Gmsh and OpenFOAM labels. `crates/talos-core/src/objects/mod.rs` owns `ArtifactKind::classify` and `sniff_msh`. Use additional evidence in the inspection registry. Distinguish filenames, directories, compound suffixes, main manifests and payloads. Keep legacy behavior independent of local solver availability.
2. Model a case as domains → partitions → mesh identities → field catalogs → time/step selections. Store exact point/cell/face association, shape, coordinates, ghost status, units, masks and component ordering. Build boundary faces before decimating and retain the inverse cell/face ID map. Do not average values across patches, partition interfaces or discontinuities.
3. Share a VTK array decoder for XML type, component count, byte order, appended offsets, compression and checked tuple lengths. Dispatch on the declared dataset type. Parallel and collection readers use the same snapshot resolver; require compatible child schemas. Route NetCDF, CGNS, Exodus, MED, PyFR and Fluent through their own schema checks before generic HDF browsing. Use bounded hyperslabs, never full transient datasets by default.
4. Reuse `crates/talos-core/src/polymesh/foam.rs`, `TalosRepo::prepare_polymesh_dir` and `python/talos_ci/server/models.py::openfoam_case_summary` where applicable. Keep `TalosRepo::preview_layout` limitations explicit: raw UGRID currently lacks the optimized preview. Expand inspection without changing existing `mesh_preview_at_rev` behavior for older clients.

Prove the common path with two tetrahedra sharing a face, two time values, a constant field and a masked sample. Verify six exterior triangles, correct region picks, an explicit constant legend and no zero substituted for missing values. Repeat across one partition boundary. Run `crates/talos-core/tests/polymesh_vcs.rs`, `ugrid.rs` and existing Workbench geometry tests when those paths change. For Fluent and CFX follow the [Ansys guide](../ansys/README.md).

**References:** [VTK XML](https://docs.vtk.org/en/latest/vtk_file_formats/vtkxml_file_format.html), [CGNS](https://cgns.org/), [Gmsh](https://gmsh.info/doc/texinfo/gmsh.html), [SU2](https://su2code.github.io/docs_v7/Mesh-File/), [code_saturne formats](https://code-saturne.org/doc/code_saturne-9.1/cs_ug_file_formats.html), [Tecplot](https://tecplot.com/cfd/), [Pointwise exports](https://www.cadence.com/doc/user-manual/file/export/cae).

## Format plans

| Format | Names and candidates | Reader approach |
|---|---|---|
| [OpenFOAM case and marker](openfoam-case.md) | `.foam`, `system/controlDict` | Snapshot dependency graph |
| [OpenFOAM dictionary](openfoam-dictionary.md) | `controlDict`, `fvSchemes`, `fvSolution` | Static record parser |
| [OpenFOAM polyMesh](openfoam-mesh.md) | `points`, `faces`, `owner`, `neighbour`, `boundary` | Geometry and topology |
| [OpenFOAM volume and surface fields](openfoam-field.md) | `U`, `p`, `T`, `k`, `omega`, `nut`, `phi` | Indexed result reader |
| [SU2 mesh](su2.md) | `.su2`, `.mesh` | Geometry and topology |
| [SU2 configuration](su2-config.md) | `.cfg` | Static record parser |
| [STAR-CCM+ simulation](star-simulation.md) | `.sim` | Local document provider |
| [STAR-CCM+ CCMIO exchange](star-ccm.md) | `.ccm`, `.ccmg` | Geometry and topology |
| [STAR-CCM+ companion candidate](star-companion.md) | `.ccmp` | Local document provider |
| [Tecplot ASCII](tecplot-ascii.md) | `.dat`, `.tec` | Geometry and topology |
| [Tecplot binary PLT](tecplot-plt.md) | `.plt` | Indexed result reader |
| [Tecplot subzone data](tecplot-szplt.md) | `.szplt` | Indexed result reader |
| [Tecplot layout](tecplot-layout.md) | `.lay` | Snapshot dependency graph |
| [Tecplot stylesheet](tecplot-style.md) | `.sty` | Static document records |
| [EnSight case](ensight-case.md) | `.case`, `.encas` | Snapshot dependency graph |
| [EnSight geometry](ensight-geometry.md) | `.geo` | Geometry and topology |
| [EnSight element variable](ensight-field.md) | `.els` | Indexed result reader |
| [EnSight server-of-servers descriptor](ensight-sos.md) | `.sos` | Snapshot dependency graph |
| [Legacy VTK](vtk-legacy.md) | `.vtk` | Geometry and topology |
| [VTK unstructured grid](vtu.md) | `.vtu` | Geometry and topology |
| [VTK polydata](vtp.md) | `.vtp` | Geometry and topology |
| [VTK image data](vti.md) | `.vti` | Geometry and topology |
| [VTK rectilinear grid](vtr.md) | `.vtr` | Geometry and topology |
| [VTK structured grid](vts.md) | `.vts` | Geometry and topology |
| [VTK multiblock dataset](vtm.md) | `.vtm` | Snapshot dependency graph |
| [Parallel VTK unstructured grid](pvtu.md) | `.pvtu` | Snapshot dependency graph |
| [Parallel VTK polydata](pvtp.md) | `.pvtp` | Snapshot dependency graph |
| [Parallel VTK image data](pvti.md) | `.pvti` | Snapshot dependency graph |
| [Parallel VTK rectilinear grid](pvtr.md) | `.pvtr` | Snapshot dependency graph |
| [Parallel VTK structured grid](pvts.md) | `.pvts` | Snapshot dependency graph |
| [ParaView data collection](pvd.md) | `.pvd` | Snapshot dependency graph |
| [CFD General Notation System](cgns.md) | `.cgns`, `.h5` | Scientific arrays |
| [XDMF mesh and array descriptor](xdmf.md) | `.xdmf`, `.xmf` | Snapshot dependency graph |
| [Exodus II](exodus.md) | `.exo`, `.e`, `.ex2`, `.gen`, `.h5` | Scientific arrays |
| [NetCDF dataset](netcdf.md) | `.nc`, `.nc4`, `.cdf`, `.h5` | Scientific arrays |
| [HDF5 container](hdf5.md) | `.h5`, `.hdf5`, `.he5` | Scientific arrays |
| [PLOT3D grid](plot3d-grid.md) | `.g`, `.xyz`, `.p3d` | Geometry and topology |
| [PLOT3D solution](plot3d-solution.md) | `.q` | Indexed result reader |
| [Structured grid connectivity](plot3d-connectivity.md) | `.nmf` | Static record parser |
| [AFLR3 UGRID](ugrid.md) | `.ugrid`, `.b8.ugrid`, `.lb8.ugrid`, `.b4.ugrid`, `.lb4.ugrid` | Geometry and topology |
| [FUN3D boundary map](mapbc.md) | `.mapbc` | Static record parser |
| [AVS unstructured cell data](avs-ucd.md) | `.ucd`, `.inp` | Geometry and topology |
| [GAMBIT neutral mesh](gambit.md) | `.neu` | Geometry and topology |
| [FieldView unstructured dataset](fieldview.md) | `.ftv`, `.fvb`, `.uns` | Indexed result reader |
| [MFEM mesh](mfem.md) | `.mesh` | Geometry and topology |
| [PyFR mesh](pyfr-mesh.md) | `.pyfrm` | Scientific arrays |
| [PyFR solution](pyfr-solution.md) | `.pyfrs` | Scientific arrays |
| [Gmsh geometry script](gmsh-source.md) | `.geo`, `.geo_unrolled` | Static record parser |
| [Gmsh MSH](gmsh-mesh.md) | `.msh` | Geometry and topology |
