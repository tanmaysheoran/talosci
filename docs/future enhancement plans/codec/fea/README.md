# Structural analysis, finite elements and multibody dynamics

[Shared implementation](../README.md) · [Name lookup](../extensions.md) · [Acceptance suite](../verification.md)

## Shared work

1. Implement an inert deck lexer with dialect-specific comment, continuation, field width, implicit exponent and include rules. Keep source byte spans. Reuse the common bulk-data subset for Nastran/OptiStruct and keyword subset for Abaqus/CalculiX. Do not manufacture a vendor when only the shared grammar is proven.
2. In a proposed `formats/fea/topology.rs`, index nodes by `(part, instance, source label)` and elements by owner and label. Resolve coordinate systems and includes before connectivity. Keep the exact source type, order, integration position and property assignments. Handle shells and beams separately. For solids, extract oriented exterior faces with a canonical corner key and keep nonmanifold warnings.
3. In a shared result mapper, require mesh identity and verify label domains before joining. Use `(analysis, subcase, step, increment, mode, time, location, layer, component)` as applicable. Never collapse repeated time values, silently average integration points or invent stress units. Keep local versus global bases and real versus imaginary components explicit.
4. Reuse `web/src/components/cad/three/meshGeometry.ts` for validated surfaces. The first field viewer should keep an undeformed outline, labeled scale factor, component selector, invalid-value mask and source record inspector. Use a matrix or time plot for nonspatial results. No solve or model regeneration belongs in a viewer.

**Fixture sequence:** start with a labeled tetrahedron and shell, then two instances with reused node labels, a two-increment result, a missing label and a mismatched mesh revision. Validate units, orientation and known values through the C3 API before adding large databases. Related formats: [Exodus](../cfd/exodus.md) for MOOSE, [XDMF](../cfd/xdmf.md) for FEniCS, [Gmsh](../cfd/gmsh-mesh.md) and [Ansys](../ansys/README.md) including LS-DYNA.

**References:** [CAE translation coverage](https://training.vcollab.com/Translators/VMoveCAE/file-formats.html), [Ansys input format matrix](https://ansyshelp.ansys.com/public/Views/Secured/corp/v261/en/opti_ug/overivew.html), [pyNastran](https://pynastran-git.readthedocs.io/en/latest/), [CalculiX](https://www.calculix.de/), [OpenRadioss](https://openradioss.org/). Require the specific solver release manual before implementing a private record type.

## Format plans

| Format | Names and candidates | Reader approach |
|---|---|---|
| [Abaqus input deck](abaqus-input.md) | `.inp` | Static record parser |
| [Abaqus model database](abaqus-cae.md) | `.cae` | Local document provider |
| [Abaqus output database](abaqus-odb.md) | `.odb` | Indexed result reader |
| [Abaqus results records](abaqus-fil.md) | `.fil` | Indexed result reader |
| [Abaqus printed output](abaqus-dat.md) | `.dat` | Time series and tables |
| [Abaqus solution messages](abaqus-msg.md) | `.msg` | Time series and tables |
| [Abaqus status file](abaqus-sta.md) | `.sta` | Time series and tables |
| [Abaqus journal](abaqus-journal.md) | `.jnl` | Static record parser |
| [Abaqus job command file](abaqus-command.md) | `.com` | Static document records |
| [Abaqus selected results](abaqus-selected.md) | `.sel` | Indexed result reader |
| [Abaqus analysis state](abaqus-state.md) | `.stt` | Local document provider |
| [Abaqus restart data](abaqus-restart.md) | `.res` | Local document provider |
| [Abaqus part and assembly records](abaqus-part.md) | `.prt` | Local document provider |
| [Nastran bulk data](nastran-bulk.md) | `.bdf`, `.nas`, `.dat`, `.fem`, `.blk` | Static record parser |
| [Nastran formatted listing](nastran-f06.md) | `.f06` | Time series and tables |
| [Nastran OUTPUT2](nastran-op2.md) | `.op2` | Indexed result reader |
| [Nastran OUTPUT4 matrices](nastran-op4.md) | `.op4` | Indexed result reader |
| [Nastran XDB results](nastran-xdb.md) | `.xdb` | Indexed result reader |
| [Nastran punch output](nastran-punch.md) | `.pch` | Time series and tables |
| [OptiStruct input deck](optistruct.md) | `.fem`, `.dat` | Static record parser |
| [HyperMesh model](hypermesh.md) | `.hm` | Local document provider |
| [HyperMesh ASCII](hypermesh-ascii.md) | `.hmascii` | Static record parser |
| [Altair H3D](hyperview-results.md) | `.h3d` | Indexed result reader |
| [HyperView session](hyperview-session.md) | `.mvw` | Snapshot dependency graph |
| [OptiStruct solver report](optistruct-log.md) | `.out` | Time series and tables |
| [Marc Mentat database](marc-model.md) | `.mud` | Local document provider |
| [Marc binary post file](marc-binary.md) | `.t16` | Indexed result reader |
| [Marc formatted post file](marc-formatted.md) | `.t19` | Indexed result reader |
| [Patran neutral packets](patran-neutral.md) | `.pat`, `.neu`, `.out` | Static record parser |
| [Patran session](patran-session.md) | `.ses` | Static document records |
| [Patran database](patran-db.md) | `.db` | Local document provider |
| [COMSOL Multiphysics model](comsol-model.md) | `.mph` | Local document provider |
| [COMSOL text mesh](comsol-text.md) | `.mphtxt` | Geometry and topology |
| [COMSOL binary mesh](comsol-binary.md) | `.mphbin` | Geometry and topology |
| [CalculiX input](calculix-deck.md) | `.inp` | Static record parser |
| [CalculiX FRD](calculix-frd.md) | `.frd` | Indexed result reader |
| [CalculiX convergence history](calculix-convergence.md) | `.cvg` | Time series and tables |
| [CalculiX status](calculix-status.md) | `.sta` | Time series and tables |
| [CalculiX printed output](calculix-print.md) | `.dat` | Time series and tables |
| [Code_Aster text mesh](aster-mesh.md) | `.mail` | Geometry and topology |
| [Code_Aster command file](aster-command.md) | `.comm` | Static record parser |
| [MED mesh and field exchange](med.md) | `.med`, `.mmed`, `.rmed` | Scientific arrays |
| [I-DEAS Universal](universal.md) | `.unv` | Geometry and topology |
| [Femap model database](femap-model.md) | `.modfem` | Local document provider |
| [Femap neutral model](femap-neutral.md) | `.neu` | Static record parser |
| [Femap output candidate](femap-output.md) | `.fno` | Indexed result reader |
| [PERMAS input](permas-deck.md) | `.dat` | Static record parser |
| [PERMAS postprocessing results](permas-post.md) | `.post` | Indexed result reader |
| [Radioss starter and engine decks](radioss.md) | `.rad` | Static record parser |
| [Radioss animation states](radioss-animation.md) | `.anm`, `*A001` | Indexed result reader |
| [OpenSees Tcl model](opensees.md) | `.tcl` | Static record parser |
| [MOOSE input](moose.md) | `.i` | Static record parser |
| [Elmer solver input](elmer-sif.md) | `.sif` | Static record parser |
| [ElmerPost solution](elmer-post.md) | `.ep` | Indexed result reader |
| [Adams solver model](adams-model.md) | `.adm` | Static record parser |
| [Adams solver command file](adams-control.md) | `.acf` | Static document records |
| [Adams View command file](adams-view.md) | `.cmd` | Static document records |
| [Adams View database](adams-database.md) | `.bin` | Local document provider |
| [Adams result channels](adams-results.md) | `.res` | Time series and tables |
| [Adams solver output](adams-log.md) | `.out` | Time series and tables |
| [Adams graphics output](adams-graphics.md) | `.gra` | Indexed result reader |
| [Simpack model](simpack-model.md) | `.spck` | Local document provider |
| [Simpack companion candidate](simpack-companion.md) | `.spckf` | Local document provider |
