# Extension and filename index

[Shared plan](README.md) · [Evidence and tie breaking](inspection.md)

325 format plans across 8 groups. The entries below are lookup hints for implementers, including candidate and historical names. This is not a list of shipped readers. Follow each link for its detection gate, interactive target and tests.

`N` denotes a numeric revision and `*` a constrained family of names. Test full suffixes case-insensitively. Match case-sensitive references and established directory roles against the original snapshot paths. Shared containers can have additional specialized readers even when a specific filename is unique here.

## Shared names

| Name | Implementation plans |
|---|---|
| `.asm` | [Creo Parametric assembly](native/creo-assembly.md) · [Solid Edge assembly](native/edge-assembly.md) |
| `.blk` | [Ansys ICEM CFD hexa blocking file](ansys/icem-blocking.md) · [Nastran bulk data](fea/nastran-bulk.md) |
| `.dat` | [Mechanical APDL input command file](ansys/mapdl-input-deck.md) · [Mechanical-generated MAPDL solver input (ds.dat)](ansys/mechanical-solver-input.md) · [Ansys Fluent legacy data file](ansys/fluent-data.md) · [Ansys Polyflow data file](ansys/polyflow-data.md) · [Abaqus printed output](fea/abaqus-dat.md) · [Nastran bulk data](fea/nastran-bulk.md) · [OptiStruct input deck](fea/optistruct.md) · [CalculiX printed output](fea/calculix-print.md) · [PERMAS input](fea/permas-deck.md) · [Tecplot ASCII](cfd/tecplot-ascii.md) · [Airfoil coordinates](systems/airfoil.md) · [XFOIL aerodynamic polar](systems/xfoil-polar.md) |
| `.db` | [Mechanical APDL binary database](ansys/mapdl-database.md) · [Patran database](fea/patran-db.md) |
| `.dsn` | [OrCAD Capture design](adjacent/orcad.md) · [SPECCTRA design interchange](adjacent/specctra.md) |
| `.fem` | [Simcenter finite element model](native/nx-fem.md) · [Nastran bulk data](fea/nastran-bulk.md) · [OptiStruct input deck](fea/optistruct.md) |
| `.geo` | [EnSight geometry](cfd/ensight-geometry.md) · [Gmsh geometry script](cfd/gmsh-source.md) |
| `.h5` | [CFD General Notation System](cfd/cgns.md) · [Exodus II](cfd/exodus.md) · [NetCDF dataset](cfd/netcdf.md) · [HDF5 container](cfd/hdf5.md) |
| `.inp` | [Mechanical APDL input command file](ansys/mapdl-input-deck.md) · [Abaqus input deck](fea/abaqus-input.md) · [CalculiX input](fea/calculix-deck.md) · [AVS unstructured cell data](cfd/avs-ucd.md) |
| `.las` | [LAS point cloud](cad/las.md) · [LAZ compressed points](cad/laz.md) |
| `.lay` | [Creo layout](native/creo-layout.md) · [Tecplot layout](cfd/tecplot-layout.md) |
| `.mat` | [Polyflow material file](ansys/polyflow-material.md) · [MATLAB MAT data](systems/matlab-mat.md) · [Dymola trajectory](systems/dymola.md) |
| `.max` | [3ds Max scene](native/3ds-max.md) · [Ansoft Maxwell legacy project candidate](ansys/maxwell-legacy.md) |
| `.mesh` | [SU2 mesh](cfd/su2.md) · [MFEM mesh](cfd/mfem.md) |
| `.msh` | [Ansys Fluent or TGrid legacy mesh file](ansys/fluent-mesh.md) · [Ansys ICEM CFD Fluent-format mesh export](ansys/icem-fluent-mesh-export.md) · [Ansys Polyflow mesh file](ansys/polyflow-mesh.md) · [Gmsh MSH](cfd/gmsh-mesh.md) |
| `.nc` | [NetCDF dataset](cfd/netcdf.md) · [Text CNC and additive G-code](manufacturing/gcode.md) |
| `.neu` | [Creo neutral exchange](native/creo-neutral.md) · [Patran neutral packets](fea/patran-neutral.md) · [Femap neutral model](fea/femap-neutral.md) · [GAMBIT neutral mesh](cfd/gambit.md) |
| `.out` | [Ansys CFX-Solver output log](ansys/cfx-solver-output.md) · [OptiStruct solver report](fea/optistruct-log.md) · [Patran neutral packets](fea/patran-neutral.md) · [Adams solver output](fea/adams-log.md) |
| `.p21` | [STEP Part 21](cad/step.md) · [Industry Foundation Classes](cad/ifc.md) · [STEP-NC machining exchange](manufacturing/step-nc.md) |
| `.prt` | [Siemens NX part or assembly](native/nx-part.md) · [Creo Parametric part](native/creo-part.md) · [Abaqus part and assembly records](fea/abaqus-part.md) |
| `.res` | [Ansys CFX results file](ansys/cfx-results.md) · [Ansys Polyflow results file](ansys/polyflow-results.md) · [Abaqus restart data](fea/abaqus-restart.md) · [Adams result channels](fea/adams-results.md) |
| `.rst` | [Mechanical APDL structural or coupled-field results](ansys/mapdl-structural-results.md) · [Polyflow restart file](ansys/polyflow-restart.md) |
| `.ses` | [Polydata session](ansys/polyflow-session.md) · [Patran session](fea/patran-session.md) |
| `.sim` | [Simcenter simulation](native/nx-simulation.md) · [STAR-CCM+ simulation](cfd/star-simulation.md) |
| `.sta` | [Abaqus status file](fea/abaqus-sta.md) · [CalculiX status](fea/calculix-status.md) |
| `.step` | [STEP Part 21](cad/step.md) · [STEP-NC machining exchange](manufacturing/step-nc.md) |
| `.stp` | [STEP Part 21](cad/step.md) · [STEP-NC machining exchange](manufacturing/step-nc.md) |
| `.trn` | [Ansys Fluent transcript](ansys/fluent-transcript.md) · [Ansys CFX transient solution](ansys/cfx-transient.md) |
| `.uns` | [Ansys ICEM CFD unstructured domain file](ansys/icem-unstructured-mesh.md) · [FieldView unstructured dataset](cfd/fieldview.md) |
| `.usd` | [USD text layer](cad/usda.md) · [USD crate](cad/usdc.md) |

## Basenames, patterns and path roles

| Name | Implementation plans |
|---|---|
| `*.aedtresults/` | [Ansys Electronics Desktop results directory](ansys/aedt-results-directory.md) |
| `*_files/` | [Ansys Workbench project and companion directory](ansys/workbench-project.md) |
| `*A001` | [Radioss animation states](fea/radioss-animation.md) |
| `binout` | [Ansys LS-DYNA binout LSDA database](ansys/lsdyna-binout.md) |
| `binout[0-9]*` | [Ansys LS-DYNA binout LSDA database](ansys/lsdyna-binout.md) |
| `boundary` | [OpenFOAM polyMesh](cfd/openfoam-mesh.md) |
| `controlDict` | [OpenFOAM dictionary](cfd/openfoam-dictionary.md) |
| `d3plot` | [Ansys LS-DYNA d3plot binary state database](ansys/lsdyna-d3plot.md) |
| `d3plot[0-9]*` | [Ansys LS-DYNA d3plot binary state database](ansys/lsdyna-d3plot.md) |
| `d3thdt` | [Ansys LS-DYNA time history binary database](ansys/lsdyna-d3thdt.md) |
| `d3thdt[0-9]*` | [Ansys LS-DYNA time history binary database](ansys/lsdyna-d3thdt.md) |
| `ds.dat` | [Mechanical-generated MAPDL solver input (ds.dat)](ansys/mechanical-solver-input.md) |
| `dynain` | [Ansys LS-DYNA dynain initial-state deck](ansys/lsdyna-dynain.md) |
| `faces` | [OpenFOAM polyMesh](cfd/openfoam-mesh.md) |
| `fvSchemes` | [OpenFOAM dictionary](cfd/openfoam-dictionary.md) |
| `fvSolution` | [OpenFOAM dictionary](cfd/openfoam-dictionary.md) |
| `glstat` | [Ansys LS-DYNA ASCII output candidate](ansys/lsdyna-ascii-output-unverified.md) |
| `k` | [OpenFOAM volume and surface fields](cfd/openfoam-field.md) |
| `neighbour` | [OpenFOAM polyMesh](cfd/openfoam-mesh.md) |
| `nodout` | [Ansys LS-DYNA ASCII output candidate](ansys/lsdyna-ascii-output-unverified.md) |
| `nut` | [OpenFOAM volume and surface fields](cfd/openfoam-field.md) |
| `omega` | [OpenFOAM volume and surface fields](cfd/openfoam-field.md) |
| `owner` | [OpenFOAM polyMesh](cfd/openfoam-mesh.md) |
| `p` | [OpenFOAM volume and surface fields](cfd/openfoam-field.md) |
| `phi` | [OpenFOAM volume and surface fields](cfd/openfoam-field.md) |
| `points` | [OpenFOAM polyMesh](cfd/openfoam-mesh.md) |
| `res*` | [Ansys Polyflow results file](ansys/polyflow-results.md) |
| `system/controlDict` | [OpenFOAM case and marker](cfd/openfoam-case.md) |
| `T` | [OpenFOAM volume and surface fields](cfd/openfoam-field.md) |
| `U` | [OpenFOAM volume and surface fields](cfd/openfoam-field.md) |

## Other suffixes

| Name | Implementation plans |
|---|---|
| `.3dm` | [Rhinoceros 3DM](native/rhino.md) |
| `.3ds` | [3D Studio interchange](cad/3ds.md) |
| `.3dxml` | [Dassault 3D XML](cad/3dxml.md) |
| `.3mf` | [3D Manufacturing Format](manufacturing/3mf.md) |
| `.acf` | [Adams solver command file](fea/adams-control.md) |
| `.ad` | [Ansys Autodyn model and save file](ansys/autodyn-model.md) |
| `.adm` | [Adams solver model](fea/adams-model.md) |
| `.adsk` | [Autodesk building component exchange](native/autodesk-exchange.md) |
| `.aedt` | [Ansys Electronics Desktop project](ansys/aedt-project.md) |
| `.aedtz` | [Ansys Electronics Desktop archive](ansys/aedt-project-archive.md) |
| `.afm` | [Simcenter assembly FEM](native/nx-assembly-fem.md) |
| `.agdb` | [Ansys DesignModeler geometry database](ansys/designmodeler-geometry.md) |
| `.amf` | [Additive Manufacturing File](manufacturing/amf.md) |
| `.anf` | [ANSYS Neutral File geometry export](ansys/ansys-neutral-file.md) |
| `.anm` | [Radioss animation states](fea/radioss-animation.md) |
| `.asc` | [Ansys LS-DYNA ASCII output candidate](ansys/lsdyna-ascii-output-unverified.md) |
| `.asm.N` | [Creo Parametric assembly](native/creo-assembly.md) |
| `.asmdot` | [SOLIDWORKS assembly template](native/solidworks-assembly-template.md) |
| `.atr` | [Ansys ICEM CFD attribute file](ansys/icem-attributes.md) |
| `.avl` | [AVL geometry](systems/avl.md) |
| `.b4.ugrid` | [AFLR3 UGRID](cfd/ugrid.md) |
| `.b8.ugrid` | [AFLR3 UGRID](cfd/ugrid.md) |
| `.bdf` | [Nastran bulk data](fea/nastran-bulk.md) |
| `.bgcode` | [Binary G-code](manufacturing/bgcode.md) |
| `.bgd` | [Ansys BladeGen blade design file](ansys/bladegen-design.md) |
| `.bin` | [Adams View database](fea/adams-database.md) |
| `.binout` | [Ansys LS-DYNA binout LSDA database](ansys/lsdyna-binout.md) |
| `.blend` | [Blender project](native/blender.md) |
| `.brd` | [Cadence Allegro board](adjacent/cadence-board.md) |
| `.c4d` | [Cinema 4D project](native/cinema4d.md) |
| `.cae` | [Abaqus model database](fea/abaqus-cae.md) |
| `.cas` | [Ansys Fluent legacy case file (text or binary sections)](ansys/fluent-case.md) |
| `.cas.gz` | [Ansys Fluent legacy case file (text or binary sections)](ansys/fluent-case.md) |
| `.cas.h5` | [Ansys Fluent Common Fluid Format HDF5 case](ansys/fluent-case-hdf5.md) |
| `.case` | [EnSight case](cfd/ensight-case.md) |
| `.CATDrawing` | [CATIA drawing](native/catia-drawing.md) |
| `.CATPart` | [CATIA part](native/catia-part.md) |
| `.CATProduct` | [CATIA product](native/catia-product.md) |
| `.ccm` | [STAR-CCM+ CCMIO exchange](cfd/star-ccm.md) |
| `.ccmg` | [STAR-CCM+ CCMIO exchange](cfd/star-ccm.md) |
| `.ccmp` | [STAR-CCM+ companion candidate](cfd/star-companion.md) |
| `.cdb` | [Mechanical APDL CDWRITE coded database archive](ansys/mapdl-cdb-archive.md) |
| `.cdf` | [NetCDF dataset](cfd/netcdf.md) |
| `.cfg` | [SU2 configuration](cfd/su2-config.md) |
| `.cfx` | [Ansys CFX-Pre case file](ansys/cfx-case.md) |
| `.cfx5` | [Ansys ICEM CFD CFX-5 mesh export](ansys/icem-cfx5-mesh-export.md) |
| `.cgns` | [CFD General Notation System](cfd/cgns.md) |
| `.cgr` | [CATIA graphical representation](native/catia-cgr.md) |
| `.cir` | [SPICE circuit netlist](adjacent/spice-netlist.md) |
| `.cli` | [Common Layer Interface](manufacturing/cli.md) |
| `.clp` | [Polyflow clips](ansys/polyflow-clp.md) |
| `.cmd` | [Adams View command file](fea/adams-view.md) |
| `.cmdb` | [Workbench CFX-Mesh or Meshing database](ansys/cfx-mesh-database.md) |
| `.cnc` | [Text CNC and additive G-code](manufacturing/gcode.md) |
| `.com` | [Abaqus job command file](fea/abaqus-command.md) |
| `.comm` | [Code_Aster command file](fea/aster-command.md) |
| `.cvg` | [CalculiX convergence history](fea/calculix-convergence.md) |
| `.d3plot` | [Ansys LS-DYNA d3plot binary state database](ansys/lsdyna-d3plot.md) |
| `.d3thdt` | [Ansys LS-DYNA time history binary database](ansys/lsdyna-d3thdt.md) |
| `.dae` | [COLLADA](cad/collada.md) |
| `.dat.gz` | [Ansys Fluent legacy data file](ansys/fluent-data.md) |
| `.dat.h5` | [Ansys Fluent Common Fluid Format HDF5 data](ansys/fluent-data-hdf5.md) |
| `.def` | [Ansys CFX-Solver input definition](ansys/cfx-definition.md) |
| `.dft` | [Solid Edge draft](native/edge-draft.md) |
| `.dra` | [Allegro symbol drawing](adjacent/cadence-symbol.md) |
| `.drl` | [Excellon drill data](adjacent/excellon.md) |
| `.drw` | [Creo drawing](native/creo-drawing.md) |
| `.drw.N` | [Creo drawing](native/creo-drawing.md) |
| `.drwdot` | [SOLIDWORKS drawing template](native/solidworks-drawing-template.md) |
| `.dsco` | [Ansys Discovery document](ansys/discovery-document.md) |
| `.dsdb` | [Legacy Mechanical simulation database](ansys/mechanical-legacy.md) |
| `.dwg` | [AutoCAD DWG](cad/dwg.md) |
| `.dws` | [Drawing standards](cad/dws.md) |
| `.dwt` | [Drawing template](cad/dwt.md) |
| `.dxdb` | [Ansys DesignXplorer database](ansys/designxplorer-database.md) |
| `.dxf` | [AutoCAD DXF](cad/dxf.md) |
| `.dyn` | [Ansys LS-DYNA keyword input deck](ansys/lsdyna-keyword-deck.md) |
| `.dynain` | [Ansys LS-DYNA dynain initial-state deck](ansys/lsdyna-dynain.md) |
| `.e` | [Exodus II](cfd/exodus.md) |
| `.e57` | [E57 scan exchange](cad/e57.md) |
| `.easm` | [eDrawings assembly](native/edrawings-assembly.md) |
| `.eddb` | [Ansys Engineering Data legacy database](ansys/engineering-data-database.md) |
| `.edrw` | [eDrawings drawing](native/edrawings-drawing.md) |
| `.els` | [EnSight element variable](cfd/ensight-field.md) |
| `.emat` | [Mechanical APDL element matrices file](ansys/mapdl-element-matrices.md) |
| `.encas` | [EnSight case](cfd/ensight-case.md) |
| `.ep` | [ElmerPost solution](fea/elmer-post.md) |
| `.eprt` | [eDrawings part](native/edrawings-part.md) |
| `.esav` | [Mechanical APDL element saved data](ansys/mapdl-element-saved-data.md) |
| `.ex2` | [Exodus II](cfd/exodus.md) |
| `.exo` | [Exodus II](cfd/exodus.md) |
| `.f06` | [Nastran formatted listing](fea/nastran-f06.md) |
| `.f3d` | [Autodesk Fusion design](native/fusion-design.md) |
| `.f3z` | [Fusion distributed design](native/fusion-archive.md) |
| `.fbc` | [Ansys ICEM CFD family boundary conditions file](ansys/icem-boundary-conditions.md) |
| `.fbx` | [Autodesk FBX](cad/fbx.md) |
| `.FCStd` | [FreeCAD document](native/freecad.md) |
| `.fedb` | [Ansys Finite Element Modeler database](ansys/fe-modeler-database.md) |
| `.fil` | [Abaqus results records](fea/abaqus-fil.md) |
| `.flprj` | [Ansys Fluent standalone project file](ansys/fluent-project.md) |
| `.fno` | [Femap output candidate](fea/femap-output.md) |
| `.foam` | [OpenFOAM case and marker](cfd/openfoam-case.md) |
| `.frd` | [CalculiX FRD](fea/calculix-frd.md) |
| `.frm` | [Creo drawing format](native/creo-format.md) |
| `.frm.N` | [Creo drawing format](native/creo-format.md) |
| `.fsp` | [Lumerical FDTD project](adjacent/lumerical.md) |
| `.ftv` | [FieldView unstructured dataset](cfd/fieldview.md) |
| `.full` | [Mechanical APDL assembled full matrices](ansys/mapdl-full-matrices.md) |
| `.fvb` | [FieldView unstructured dataset](cfd/fieldview.md) |
| `.g` | [PLOT3D grid](cfd/plot3d-grid.md) |
| `.gbl` | [Gerber artwork layers](adjacent/gerber.md) |
| `.gbo` | [Gerber artwork layers](adjacent/gerber.md) |
| `.gbr` | [Gerber artwork layers](adjacent/gerber.md) |
| `.gbs` | [Gerber artwork layers](adjacent/gerber.md) |
| `.gco` | [Text CNC and additive G-code](manufacturing/gcode.md) |
| `.gcode` | [Text CNC and additive G-code](manufacturing/gcode.md) |
| `.gen` | [Exodus II](cfd/exodus.md) |
| `.geo_unrolled` | [Gmsh geometry script](cfd/gmsh-source.md) |
| `.ger` | [Gerber artwork layers](adjacent/gerber.md) |
| `.glb` | [Binary glTF](cad/glb.md) |
| `.gltf` | [glTF JSON scene](cad/gltf.md) |
| `.gra` | [Adams graphics output](fea/adams-graphics.md) |
| `.gtl` | [Gerber artwork layers](adjacent/gerber.md) |
| `.gtm` | [Ansys CFX and TurboGrid .gtm mesh file](ansys/cfx-gtm-mesh.md) |
| `.gto` | [Gerber artwork layers](adjacent/gerber.md) |
| `.gts` | [Gerber artwork layers](adjacent/gerber.md) |
| `.gx` | [FlashForge GX](manufacturing/flashforge-gx.md) |
| `.h3d` | [Altair H3D](fea/hyperview-results.md) |
| `.hdf5` | [HDF5 container](cfd/hdf5.md) |
| `.he5` | [HDF5 container](cfd/hdf5.md) |
| `.hfss` | [Ansoft HFSS legacy project](ansys/hfss-legacy-project.md) |
| `.hm` | [HyperMesh model](fea/hypermesh.md) |
| `.hmascii` | [HyperMesh ASCII](fea/hypermesh-ascii.md) |
| `.i` | [MOOSE input](fea/moose.md) |
| `.iam` | [Autodesk Inventor assembly](native/inventor-assembly.md) |
| `.ide` | [Inventor iFeature](native/inventor-ifeature.md) |
| `.idw` | [Autodesk Inventor drawing](native/inventor-drawing.md) |
| `.ifc` | [Industry Foundation Classes](cad/ifc.md) |
| `.ifczip` | [Packaged IFC](cad/ifczip.md) |
| `.iges` | [IGES](cad/iges.md) |
| `.igs` | [IGES](cad/iges.md) |
| `.ipn` | [Inventor presentation](native/inventor-presentation.md) |
| `.ipt` | [Autodesk Inventor part](native/inventor-part.md) |
| `.jnl` | [Abaqus journal](fea/abaqus-journal.md) |
| `.jou` | [Ansys Fluent journal](ansys/fluent-journal.md) |
| `.jt` | [JT product visualization](cad/jt.md) |
| `.k` | [Ansys LS-DYNA keyword input deck](ansys/lsdyna-keyword-deck.md) |
| `.key` | [Ansys LS-DYNA keyword input deck](ansys/lsdyna-keyword-deck.md) |
| `.kicad_pcb` | [KiCad printed circuit board](adjacent/kicad-board.md) |
| `.kicad_pro` | [KiCad project settings](adjacent/kicad-project.md) |
| `.kicad_sch` | [KiCad schematic](adjacent/kicad-schematic.md) |
| `.lay.N` | [Creo layout](native/creo-layout.md) |
| `.laz` | [LAZ compressed points](cad/laz.md) |
| `.lb4.ugrid` | [AFLR3 UGRID](cfd/ugrid.md) |
| `.lb8.ugrid` | [AFLR3 UGRID](cfd/ugrid.md) |
| `.lib` | [SPICE model library](adjacent/spice-library.md) |
| `.log` | [Polyflow listing](ansys/polyflow-listing.md) |
| `.lst` | [Polyflow listing](ansys/polyflow-listing.md) |
| `.lvproj` | [LabVIEW project](systems/labview-project.md) |
| `.m` | [MATLAB program](systems/matlab-source.md) |
| `.ma` | [Maya ASCII](native/maya-ascii.md) |
| `.mac` | [Mechanical APDL macro file](ansys/mapdl-macro.md) |
| `.mail` | [Code_Aster text mesh](fea/aster-mesh.md) |
| `.makerbot` | [MakerBot print package](manufacturing/makerbot.md) |
| `.mapbc` | [FUN3D boundary map](cfd/mapbc.md) |
| `.mass` | [AVL mass distribution](systems/avl-mass.md) |
| `.mb` | [Maya binary](native/maya-binary.md) |
| `.mdef` | [Ansys CFX multi-configuration definition](ansys/cfx-multiconfig-definition.md) |
| `.mdl` | [Simulink MDL](systems/simulink-legacy.md) |
| `.mechdat` | [Ansys Mechanical standalone database](ansys/mechanical-standalone-database.md) |
| `.mechdb` | [Ansys Mechanical database inside a Workbench project](ansys/mechanical-database.md) |
| `.mechpz` | [Ansys Mechanical standalone archive](ansys/mechanical-archive.md) |
| `.med` | [MED mesh and field exchange](fea/med.md) |
| `.meshdat` | [Ansys Meshing standalone database](ansys/meshing-standalone-database.md) |
| `.mix` | [Polyflow mixing data](ansys/polyflow-mix.md) |
| `.mlx` | [MATLAB Live Script](systems/matlab-live.md) |
| `.mmed` | [MED mesh and field exchange](fea/med.md) |
| `.mo` | [Modelica source](systems/modelica.md) |
| `.mode` | [Mechanical APDL modal matrices file](ansys/mapdl-modal-matrices.md) |
| `.modfem` | [Femap model database](fea/femap-model.md) |
| `.mos` | [Modelica script](systems/modelica-script.md) |
| `.mph` | [COMSOL Multiphysics model](fea/comsol-model.md) |
| `.mphbin` | [COMSOL binary mesh](fea/comsol-binary.md) |
| `.mphtxt` | [COMSOL text mesh](fea/comsol-text.md) |
| `.mres` | [Ansys CFX multi-configuration results](ansys/cfx-multiconfig-results.md) |
| `.msg` | [Abaqus solution messages](fea/abaqus-msg.md) |
| `.msh.gz` | [Ansys Fluent or TGrid legacy mesh file](ansys/fluent-mesh.md) |
| `.msh.h5` | [Ansys Fluent Common Fluid Format HDF5 mesh](ansys/fluent-mesh-hdf5.md) |
| `.mshdb` | [Ansys Meshing database inside a Workbench project](ansys/meshing-database.md) |
| `.mtl` | [Wavefront material library](cad/mtl.md) |
| `.mud` | [Marc Mentat database](fea/marc-model.md) |
| `.mvw` | [HyperView session](fea/hyperview-session.md) |
| `.mxwl` | [Ansoft Maxwell legacy project candidate](ansys/maxwell-legacy.md) |
| `.nas` | [Nastran bulk data](fea/nastran-bulk.md) |
| `.nc4` | [NetCDF dataset](cfd/netcdf.md) |
| `.ngc` | [Text CNC and additive G-code](manufacturing/gcode.md) |
| `.nmf` | [Structured grid connectivity](cfd/plot3d-connectivity.md) |
| `.obj` | [Wavefront OBJ](cad/obj.md) |
| `.odb` | [Abaqus output database](fea/abaqus-odb.md) |
| `.op2` | [Nastran OUTPUT2](fea/nastran-op2.md) |
| `.op4` | [Nastran OUTPUT4 matrices](fea/nastran-op4.md) |
| `.osav` | [Mechanical APDL previous-substep element saved data](ansys/mapdl-old-element-saved-data.md) |
| `.p3d` | [PLOT3D grid](cfd/plot3d-grid.md) |
| `.par` | [Solid Edge part](native/edge-part.md) |
| `.pat` | [Patran neutral packets](fea/patran-neutral.md) |
| `.PcbDoc` | [Altium PCB document](adjacent/altium-board.md) |
| `.pch` | [Nastran punch output](fea/nastran-punch.md) |
| `.plt` | [Tecplot binary PLT](cfd/tecplot-plt.md) |
| `.ply` | [Polygon File Format](cad/ply.md) |
| `.polar` | [XFOIL aerodynamic polar](systems/xfoil-polar.md) |
| `.poly` | [Ansys Polyflow mesh export from Ansys Meshing](ansys/polyflow-mesh-export.md) |
| `.post` | [PERMAS postprocessing results](fea/permas-post.md) |
| `.PrjPCB` | [Altium PCB project](adjacent/altium-project.md) |
| `.prof` | [Ansys Fluent boundary profile file](ansys/fluent-profile.md) |
| `.prt.N` | [Creo Parametric part](native/creo-part.md) |
| `.prtdot` | [SOLIDWORKS part template](native/solidworks-part-template.md) |
| `.psm` | [Solid Edge sheet metal](native/edge-sheet.md) |
| `.pub` | [Polyflow publishing data](ansys/polyflow-pub.md) |
| `.pvd` | [ParaView data collection](cfd/pvd.md) |
| `.pvti` | [Parallel VTK image data](cfd/pvti.md) |
| `.pvtp` | [Parallel VTK polydata](cfd/pvtp.md) |
| `.pvtr` | [Parallel VTK rectilinear grid](cfd/pvtr.md) |
| `.pvts` | [Parallel VTK structured grid](cfd/pvts.md) |
| `.pvtu` | [Parallel VTK unstructured grid](cfd/pvtu.md) |
| `.pwd` | [Solid Edge weldment](native/edge-weldment.md) |
| `.pyfrm` | [PyFR mesh](cfd/pyfr-mesh.md) |
| `.pyfrs` | [PyFR solution](cfd/pyfr-solution.md) |
| `.q` | [PLOT3D solution](cfd/plot3d-solution.md) |
| `.q3d` | [Ansoft Q3D Extractor legacy project](ansys/q3d-legacy-project.md) |
| `.rad` | [Radioss starter and engine decks](fea/radioss.md) |
| `.rdsp` | [Mechanical APDL reduced displacement file](ansys/mapdl-reduced-displacement.md) |
| `.rfa` | [Revit family](native/revit-family.md) |
| `.rfl` | [Mechanical APDL FLOTRAN legacy CFD results](ansys/mapdl-flotran-results.md) |
| `.rmed` | [MED mesh and field exchange](fea/med.md) |
| `.rmg` | [Mechanical APDL magnetic results](ansys/mapdl-magnetic-results.md) |
| `.rstp` | [Mechanical APDL linear perturbation results](ansys/mapdl-perturbation-results.md) |
| `.rsx` | [Ansys Mesh Morpher database](ansys/mesh-morpher.md) |
| `.rth` | [Mechanical APDL thermal results](ansys/mapdl-thermal-results.md) |
| `.rvt` | [Revit project](native/revit-project.md) |
| `.sab` | [ACIS SAB](cad/acis-binary.md) |
| `.sat` | [ACIS SAT](cad/acis-text.md) |
| `.scad` | [OpenSCAD source](native/openscad.md) |
| `.scdoc` | [Ansys SpaceClaim design document](ansys/spaceclaim-document.md) |
| `.SchDoc` | [Altium schematic document](adjacent/altium-schematic.md) |
| `.sec` | [Creo sketch section](native/creo-section.md) |
| `.sec.N` | [Creo sketch section](native/creo-section.md) |
| `.sel` | [Abaqus selected results](fea/abaqus-selected.md) |
| `.sif` | [Elmer solver input](fea/elmer-sif.md) |
| `.skb` | [SketchUp model and backup](native/sketchup.md) |
| `.skp` | [SketchUp model and backup](native/sketchup.md) |
| `.slc` | [SLC slice contours](manufacturing/slc.md) |
| `.sldasm` | [SOLIDWORKS assembly](native/solidworks-assembly.md) |
| `.sldblk` | [SOLIDWORKS sketch block](native/solidworks-block.md) |
| `.slddrt` | [SOLIDWORKS sheet format](native/solidworks-sheet-format.md) |
| `.slddrw` | [SOLIDWORKS drawing](native/solidworks-drawing.md) |
| `.sldmat` | [SOLIDWORKS material database](native/solidworks-material.md) |
| `.sldprt` | [SOLIDWORKS part](native/solidworks-part.md) |
| `.slx` | [Simulink SLX](systems/simulink.md) |
| `.sos` | [EnSight server-of-servers descriptor](cfd/ensight-sos.md) |
| `.sp` | [SPICE circuit netlist](adjacent/spice-netlist.md) |
| `.spck` | [Simpack model](fea/simpack-model.md) |
| `.spckf` | [Simpack companion candidate](fea/simpack-companion.md) |
| `.stl` | [STL surface](cad/stl.md) |
| `.stpnc` | [STEP-NC machining exchange](manufacturing/step-nc.md) |
| `.stpz` | [Compressed STEP](cad/step-zip.md) |
| `.stt` | [Abaqus analysis state](fea/abaqus-state.md) |
| `.sty` | [Tecplot stylesheet](cfd/tecplot-style.md) |
| `.su2` | [SU2 mesh](cfd/su2.md) |
| `.szplt` | [Tecplot subzone data](cfd/tecplot-szplt.md) |
| `.t16` | [Marc binary post file](fea/marc-binary.md) |
| `.t19` | [Marc formatted post file](fea/marc-formatted.md) |
| `.tap` | [Text CNC and additive G-code](manufacturing/gcode.md) |
| `.tcl` | [OpenSees Tcl model](fea/opensees.md) |
| `.tec` | [Tecplot ASCII](cfd/tecplot-ascii.md) |
| `.tgf` | [Ansys TGrid faceted geometry](ansys/fluent-tgf.md) |
| `.tin` | [Ansys ICEM CFD tetin geometry](ansys/icem-tetin-geometry.md) |
| `.ucd` | [AVS unstructured cell data](cfd/avs-ucd.md) |
| `.ugrid` | [AFLR3 UGRID](cfd/ugrid.md) |
| `.unv` | [I-DEAS Universal](fea/universal.md) |
| `.usda` | [USD text layer](cad/usda.md) |
| `.usdc` | [USD crate](cad/usdc.md) |
| `.usdz` | [USD package](cad/usdz.md) |
| `.vi` | [LabVIEW virtual instrument](systems/labview-vi.md) |
| `.vsp` | [Legacy Vehicle Sketch Pad](systems/openvsp-legacy.md) |
| `.vsp3` | [OpenVSP 3 model](systems/openvsp.md) |
| `.vti` | [VTK image data](cfd/vti.md) |
| `.vtk` | [Legacy VTK](cfd/vtk-legacy.md) |
| `.vtm` | [VTK multiblock dataset](cfd/vtm.md) |
| `.vtp` | [VTK polydata](cfd/vtp.md) |
| `.vtr` | [VTK rectilinear grid](cfd/vtr.md) |
| `.vts` | [VTK structured grid](cfd/vts.md) |
| `.vtu` | [VTK unstructured grid](cfd/vtu.md) |
| `.wbdb` | [Ansys Workbench 11-era legacy project database](ansys/workbench-legacy-database.md) |
| `.wbpj` | [Ansys Workbench project and companion directory](ansys/workbench-project.md) |
| `.wbpz` | [Ansys Workbench project archive](ansys/workbench-project-archive.md) |
| `.wrl` | [VRML world](cad/vrml.md) |
| `.x3d` | [X3D XML](cad/x3d.md) |
| `.x3db` | [X3D binary encoding](cad/x3db.md) |
| `.x3dv` | [X3D Classic encoding](cad/x3dv.md) |
| `.x_b` | [Parasolid binary transmit](cad/parasolid-binary.md) |
| `.x_t` | [Parasolid text transmit](cad/parasolid-text.md) |
| `.xdb` | [Nastran XDB results](fea/nastran-xdb.md) |
| `.xdmf` | [XDMF mesh and array descriptor](cfd/xdmf.md) |
| `.xfl` | [XFLR5 project](systems/xflr5.md) |
| `.xmf` | [XDMF mesh and array descriptor](cfd/xdmf.md) |
| `.xyz` | [PLOT3D grid](cfd/plot3d-grid.md) |
| `.zmx` | [OpticStudio text lens](adjacent/zemax-text.md) |
| `.zos` | [OpticStudio binary lens](adjacent/zemax-binary.md) |
