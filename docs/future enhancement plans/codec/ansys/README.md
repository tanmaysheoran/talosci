# Ansys projects, models and solutions

[Shared implementation](../README.md) · [Name lookup](../extensions.md) · [Acceptance suite](../verification.md)

## Shared work

1. Start with a Workbench `.wbpj` and its saved `<stem>_files/` directory, plus a separately exported `.wbpz`. Resolve `dp0` and further design points, system/cell identifiers and referenced inputs through the immutable tree. Never point an installed application at the original repository. Map all archive runs into distinct virtual namespaces.
2. Keep a job key of project, design point, system, analysis and saved run. Attach matching cases, meshes, output files and restart parts by proven role and internal identity. Filename and timestamp alone do not establish a pair. A shared file can appear under several cells. Preserve incomplete projects as graphs with explicit missing edges.
3. Check Fluent `.cas.h5`, `.msh.h5`, `.dat.h5` before generic [HDF5](../cfd/hdf5.md). Preserve `mesh.fluent` and current `.msh` discrimination in `ArtifactKind::classify`. A generic HDF signature only proves container type. Confirm the solver hierarchy and release. A bare `.dat` can be an APDL deck, Fluent solution or unrelated data; a `.rst` may be documentation.
4. Implement Fluent mesh first, then case and finally data. Join by zone and face/cell topology with association checks; require configuration, field location, components, time and physical units. For Mechanical, use a tiny mesh and an approved corresponding result. Preserve node/element IDs, coordinate systems, section layers and load-step/substep identity. Keep solver estimates and saved values separate.
5. Keep MAPDL commands, Workbench journals, Fluent Scheme, user functions, AEDT scripts and LS-DYNA keywords inert. Introduce optional local adapters for documented file readers only; qualify provider licensing per worker. An interactive desktop product does not guarantee safe headless inspection. For inaccessible data use metadata and reviewed source-bound exports.

**Integration:** use `crates/talos-core/tests/engineering_formats.rs` for current and conflicting classifications. See `python/talos_ci/server/models.py::openfoam_case_summary` for the current case-summary surface. Add independent C3 inspection tests for a missing design point, stale case/solution pair, inaccessible provider and successful historical read after an unrelated working-tree edit.

### Evidence to collect before enabling readers

- For each proprietary database, capture the writer release, selected save options, known project relationships and an independent export of the facts under test. A matching header is only a candidate until the document role is established. For `header_signature` return an allowlisted signature label, never arbitrary bytes. A card or file inventory represents partial support until the interactive action passes.
- For MAPDL use the release-specific binary record tables, including word sizes, file identifiers, byte order, compression and pointer units. Validate every record against bounds. Test reStructuredText under `.rst`, SQLite under `.db` and unrelated solver logs under `.out` before enabling detection.
- For Fluent CFF compare an independently inspected case, mesh and solution from the same release with another run having identical zone names but different connectivity. Treat the HDF group paths in these plans as proposed checks to verify on those files. Keep a mismatched solution available for tabular inspection only.
- The [Polyflow Workbench file guide](https://ansyshelp.ansys.com/public/Views/Secured/corp/v242/en/poly_pfwb/pwb_wb_sec_wb_file_struct.html) documents publishing, mixing, clips, restart and project roles. It does not establish the internal byte encodings. See the [Meshing User’s Guide](https://ansyshelp.ansys.com/public/Views/Secured/corp/v261/en/pdf/ANSYS_Meshing_Users_Guide.pdf) for TGrid `.tgf` exports and the [Mechanical APDL Programmer’s Reference](https://ansyshelp.ansys.com/public/Views/Secured/corp/v251/en/pdf/ANSYS_Mechanical_APDL_Programmers_Reference.pdf) for record layouts. Verify the actual writer release before choosing a decoder.

**References:** [Workbench file types](https://ansyshelp.ansys.com/public/Views/Secured/corp/v261/en/wb2_help/wb2h_wbfiles.html), [MAPDL file identifiers](https://ansyshelp.ansys.com/public/Views/Secured/corp/v261/en/ans_bas/Hlp_G_BAS18_4.html), [Fluent import formats](https://ansyshelp.ansys.com/public/Views/Secured/corp/v261/en/flu_ug/flu_ug_FileImport.html), [Ansys file-format overview](https://ansyshelp.ansys.com/public/Views/Secured/corp/v261/en/opti_ug/overivew.html), [DPF Core](https://dpf.docs.pyansys.com/), [PyFluent](https://fluent.docs.pyansys.com/). Check the actual writer release and API entitlements for each fixture.

## Format plans

| Format | Names and candidates | Reader approach |
|---|---|---|
| [Ansys Workbench project and companion directory](workbench-project.md) | `.wbpj`, `*_files/` | Snapshot dependency graph |
| [Ansys Workbench project archive](workbench-project-archive.md) | `.wbpz` | Package directory and members |
| [Ansys Workbench 11-era legacy project database](workbench-legacy-database.md) | `.wbdb` | Snapshot dependency graph |
| [Ansys DesignModeler geometry database](designmodeler-geometry.md) | `.agdb` | Local document provider |
| [Ansys SpaceClaim design document](spaceclaim-document.md) | `.scdoc` | Scene graph and geometry |
| [Ansys Discovery document](discovery-document.md) | `.dsco` | Scene graph and geometry |
| [Mechanical APDL binary database](mapdl-database.md) | `.db` | Local document provider |
| [Mechanical APDL CDWRITE coded database archive](mapdl-cdb-archive.md) | `.cdb` | Static record parser |
| [Mechanical APDL input command file](mapdl-input-deck.md) | `.inp`, `.dat` | Static record parser |
| [Mechanical-generated MAPDL solver input (ds.dat)](mechanical-solver-input.md) | `.dat`, `ds.dat` | Static record parser |
| [Mechanical APDL macro file](mapdl-macro.md) | `.mac` | Static document records |
| [ANSYS Neutral File geometry export](ansys-neutral-file.md) | `.anf` | Static record parser |
| [Mechanical APDL structural or coupled-field results](mapdl-structural-results.md) | `.rst` | Indexed result reader |
| [Mechanical APDL thermal results](mapdl-thermal-results.md) | `.rth` | Indexed result reader |
| [Mechanical APDL magnetic results](mapdl-magnetic-results.md) | `.rmg` | Indexed result reader |
| [Mechanical APDL FLOTRAN legacy CFD results](mapdl-flotran-results.md) | `.rfl` | Indexed result reader |
| [Mechanical APDL linear perturbation results](mapdl-perturbation-results.md) | `.rstp` | Indexed result reader |
| [Mechanical APDL reduced displacement file](mapdl-reduced-displacement.md) | `.rdsp` | Indexed result reader |
| [Mechanical APDL modal matrices file](mapdl-modal-matrices.md) | `.mode` | Indexed result reader |
| [Mechanical APDL element matrices file](mapdl-element-matrices.md) | `.emat` | Indexed result reader |
| [Mechanical APDL element saved data](mapdl-element-saved-data.md) | `.esav` | Local document provider |
| [Mechanical APDL previous-substep element saved data](mapdl-old-element-saved-data.md) | `.osav` | Local document provider |
| [Mechanical APDL assembled full matrices](mapdl-full-matrices.md) | `.full` | Indexed result reader |
| [Ansys Mechanical database inside a Workbench project](mechanical-database.md) | `.mechdb` | Local document provider |
| [Ansys Mechanical standalone database](mechanical-standalone-database.md) | `.mechdat` | Local document provider |
| [Ansys Mechanical standalone archive](mechanical-archive.md) | `.mechpz` | Package directory and members |
| [Workbench CFX-Mesh or Meshing database](cfx-mesh-database.md) | `.cmdb` | Local document provider |
| [Ansys Meshing database inside a Workbench project](meshing-database.md) | `.mshdb` | Local document provider |
| [Ansys Meshing standalone database](meshing-standalone-database.md) | `.meshdat` | Local document provider |
| [Ansys Engineering Data legacy database](engineering-data-database.md) | `.eddb` | Local document provider |
| [Ansys DesignXplorer database](designxplorer-database.md) | `.dxdb` | Local document provider |
| [Ansys Mesh Morpher database](mesh-morpher.md) | `.rsx` | Local document provider |
| [Ansys Finite Element Modeler database](fe-modeler-database.md) | `.fedb` | Local document provider |
| [Ansys Fluent legacy case file (text or binary sections)](fluent-case.md) | `.cas`, `.cas.gz` | Static record parser |
| [Ansys Fluent legacy data file](fluent-data.md) | `.dat`, `.dat.gz` | Indexed result reader |
| [Ansys Fluent or TGrid legacy mesh file](fluent-mesh.md) | `.msh`, `.msh.gz` | Geometry and topology |
| [Ansys Fluent Common Fluid Format HDF5 case](fluent-case-hdf5.md) | `.cas.h5` | Scientific arrays |
| [Ansys Fluent Common Fluid Format HDF5 data](fluent-data-hdf5.md) | `.dat.h5` | Scientific arrays |
| [Ansys Fluent Common Fluid Format HDF5 mesh](fluent-mesh-hdf5.md) | `.msh.h5` | Scientific arrays |
| [Ansys Fluent standalone project file](fluent-project.md) | `.flprj` | Snapshot dependency graph |
| [Ansys Fluent journal](fluent-journal.md) | `.jou` | Static document records |
| [Ansys TGrid faceted geometry](fluent-tgf.md) | `.tgf` | Geometry and topology |
| [Ansys Fluent boundary profile file](fluent-profile.md) | `.prof` | Time series and tables |
| [Ansys Fluent transcript](fluent-transcript.md) | `.trn` | Time series and tables |
| [Ansys CFX-Pre case file](cfx-case.md) | `.cfx` | Local document provider |
| [Ansys CFX-Solver input definition](cfx-definition.md) | `.def` | Local document provider |
| [Ansys CFX multi-configuration definition](cfx-multiconfig-definition.md) | `.mdef` | Local document provider |
| [Ansys CFX results file](cfx-results.md) | `.res` | Indexed result reader |
| [Ansys CFX multi-configuration results](cfx-multiconfig-results.md) | `.mres` | Indexed result reader |
| [Ansys CFX and TurboGrid .gtm mesh file](cfx-gtm-mesh.md) | `.gtm` | Geometry and topology |
| [Ansys CFX-Solver output log](cfx-solver-output.md) | `.out` | Time series and tables |
| [Ansys ICEM CFD tetin geometry](icem-tetin-geometry.md) | `.tin` | Scene graph and geometry |
| [Ansys ICEM CFD hexa blocking file](icem-blocking.md) | `.blk` | Geometry and topology |
| [Ansys ICEM CFD unstructured domain file](icem-unstructured-mesh.md) | `.uns` | Local document provider |
| [Ansys ICEM CFD family boundary conditions file](icem-boundary-conditions.md) | `.fbc` | Static document records |
| [Ansys ICEM CFD attribute file](icem-attributes.md) | `.atr` | Static document records |
| [Ansys ICEM CFD Fluent-format mesh export](icem-fluent-mesh-export.md) | `.msh` | Geometry and topology |
| [Ansys ICEM CFD CFX-5 mesh export](icem-cfx5-mesh-export.md) | `.cfx5` | Geometry and topology |
| [Ansys Electronics Desktop project](aedt-project.md) | `.aedt` | Snapshot dependency graph |
| [Ansys Electronics Desktop archive](aedt-project-archive.md) | `.aedtz` | Package directory and members |
| [Ansoft HFSS legacy project](hfss-legacy-project.md) | `.hfss` | Snapshot dependency graph |
| [Ansoft Maxwell legacy project candidate](maxwell-legacy.md) | `.mxwl`, `.max` | Snapshot dependency graph |
| [Ansoft Q3D Extractor legacy project](q3d-legacy-project.md) | `.q3d` | Snapshot dependency graph |
| [Ansys Electronics Desktop results directory](aedt-results-directory.md) | `*.aedtresults/` | Snapshot dependency graph |
| [Ansys LS-DYNA keyword input deck](lsdyna-keyword-deck.md) | `.k`, `.key`, `.dyn` | Static record parser |
| [Ansys LS-DYNA dynain initial-state deck](lsdyna-dynain.md) | `.dynain`, `dynain` | Static record parser |
| [Ansys LS-DYNA d3plot binary state database](lsdyna-d3plot.md) | `d3plot`, `d3plot[0-9]*`, `.d3plot` | Indexed result reader |
| [Ansys LS-DYNA time history binary database](lsdyna-d3thdt.md) | `d3thdt`, `d3thdt[0-9]*`, `.d3thdt` | Time series and tables |
| [Ansys LS-DYNA binout LSDA database](lsdyna-binout.md) | `binout`, `binout[0-9]*`, `.binout` | Time series and tables |
| [Ansys LS-DYNA ASCII output candidate](lsdyna-ascii-output-unverified.md) | `.asc`, `glstat`, `nodout` | Time series and tables |
| [Ansys Autodyn model and save file](autodyn-model.md) | `.ad` | Local document provider |
| [Ansys Polyflow mesh export from Ansys Meshing](polyflow-mesh-export.md) | `.poly` | Geometry and topology |
| [Ansys Polyflow data file](polyflow-data.md) | `.dat` | Static record parser |
| [Ansys Polyflow results file](polyflow-results.md) | `.res`, `res*` | Indexed result reader |
| [Ansys Polyflow mesh file](polyflow-mesh.md) | `.msh` | Geometry and topology |
| [Polyflow publishing data](polyflow-pub.md) | `.pub` | Local document provider |
| [Polyflow mixing data](polyflow-mix.md) | `.mix` | Local document provider |
| [Polyflow clips](polyflow-clp.md) | `.clp` | Local document provider |
| [Ansys BladeGen blade design file](bladegen-design.md) | `.bgd` | Scene graph and geometry |
| [Ansys CFX transient solution](cfx-transient.md) | `.trn` | Indexed result reader |
| [Polyflow restart file](polyflow-restart.md) | `.rst` | Local document provider |
| [Polyflow listing](polyflow-listing.md) | `.lst`, `.log` | Time series and tables |
| [Polyflow material file](polyflow-material.md) | `.mat` | Local document provider |
| [Polydata session](polyflow-session.md) | `.ses` | Static document records |
| [Legacy Mechanical simulation database](mechanical-legacy.md) | `.dsdb` | Local document provider |
