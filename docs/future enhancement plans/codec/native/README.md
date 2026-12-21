# Native CAD and design documents

[Shared implementation](../README.md) · [Name lookup](../extensions.md) · [Acceptance suite](../verification.md)

## Shared work

1. Begin with the [SolidWorks part](solidworks-part.md), [assembly](solidworks-assembly.md) and [drawing](solidworks-drawing.md). Use `crates/talos-core/src/objects/mod.rs::ArtifactKind::classify` as the legacy label boundary. Existing SolidWorks roles share `cad.solidworks`; do not split historical records. `python/talos_ci/server/files.py::file_kind` currently protects native bytes from the text editor. Keep that regression in `tests/test_model_file_kinds.py`.
2. Define an optional document provider in `python/talos_ci/formats/native/` per product where needed. Record supported operating systems, document releases, save role, available calls and feature entitlements. Separate metadata, cached images, geometry and full product-structure capabilities. Probe installed capabilities only when explicitly enabled. Keep publisher restrictions visible.
3. Work from static structures first. For a proven compound document, cap stream chains, reject loops and truncate property catalogs at the shared limit. A compound-file signature alone says nothing about the authoring tool. ZIP-based designs share the bounded directory scanner with 3MF. For undocumented streams require approved reader evidence; never invent offsets.
4. Specify an export association as source content hash, configuration/representation, export hash, provider/version, units and transform. Accept it only when both files are authorized snapshot inputs and all keys agree. Never adopt a nearby STEP as the authoritative model. Preserve the original native file for checkout.
5. Emit an occurrence graph with definition ID, source path, saved revision, active configuration, suppression, transform, link state and representation fidelity. Keep virtual components distinct from missing files. Test repeated parts, missing child, linked library, suppressed item and changed external child with unchanged root. Sheet scale applies to paper display and never changes the physical model.

The existing [P3-10](../../../FUTURE_ENHANCEMENTS.md) dependency graph is a future consumer. Limit this phase to inspection. Read `docs/architecture/workers.yaml` for optional CAD dependency ownership. Require one supported real document and one newer unsupported release before claiming any product-specific version range.

**References:** [Onshape format and assembly requirements](https://cad.onshape.com/help/Content/File/supported_file_formats.htm), [Autodesk translation matrix](https://help.autodesk.com/cloudhelp/2026/ENU/VRED-Basics/files/Getting-Started/VRED_Supported_File_Formats.html), [SOLIDWORKS Document Manager](https://help.solidworks.com/2025/english/api/swdocmgrapi/Welcome-swdocmgrapi.html), [openNURBS](https://developer.rhino3d.com/guides/opennurbs/). Translation matrices indicate possible coverage, not rights to redistribute a reader.

## Format plans

| Format | Names and candidates | Reader approach |
|---|---|---|
| [SOLIDWORKS part](solidworks-part.md) | `.sldprt` | Local document provider |
| [SOLIDWORKS assembly](solidworks-assembly.md) | `.sldasm` | Local document provider |
| [SOLIDWORKS drawing](solidworks-drawing.md) | `.slddrw` | Local document provider |
| [SOLIDWORKS sketch block](solidworks-block.md) | `.sldblk` | Local document provider |
| [SOLIDWORKS sheet format](solidworks-sheet-format.md) | `.slddrt` | Local document provider |
| [SOLIDWORKS part template](solidworks-part-template.md) | `.prtdot` | Local document provider |
| [SOLIDWORKS assembly template](solidworks-assembly-template.md) | `.asmdot` | Local document provider |
| [SOLIDWORKS drawing template](solidworks-drawing-template.md) | `.drwdot` | Local document provider |
| [SOLIDWORKS material database](solidworks-material.md) | `.sldmat` | Static document records |
| [eDrawings part](edrawings-part.md) | `.eprt` | Local document provider |
| [eDrawings assembly](edrawings-assembly.md) | `.easm` | Local document provider |
| [eDrawings drawing](edrawings-drawing.md) | `.edrw` | Local document provider |
| [Siemens NX part or assembly](nx-part.md) | `.prt` | Local document provider |
| [Simcenter finite element model](nx-fem.md) | `.fem` | Local document provider |
| [Simcenter simulation](nx-simulation.md) | `.sim` | Snapshot dependency graph |
| [Simcenter assembly FEM](nx-assembly-fem.md) | `.afm` | Snapshot dependency graph |
| [Creo Parametric part](creo-part.md) | `.prt`, `.prt.N` | Local document provider |
| [Creo Parametric assembly](creo-assembly.md) | `.asm`, `.asm.N` | Local document provider |
| [Creo drawing](creo-drawing.md) | `.drw`, `.drw.N` | Local document provider |
| [Creo drawing format](creo-format.md) | `.frm`, `.frm.N` | Local document provider |
| [Creo layout](creo-layout.md) | `.lay`, `.lay.N` | Local document provider |
| [Creo sketch section](creo-section.md) | `.sec`, `.sec.N` | Local document provider |
| [Creo neutral exchange](creo-neutral.md) | `.neu` | Local document provider |
| [CATIA part](catia-part.md) | `.CATPart` | Local document provider |
| [CATIA product](catia-product.md) | `.CATProduct` | Local document provider |
| [CATIA drawing](catia-drawing.md) | `.CATDrawing` | Local document provider |
| [CATIA graphical representation](catia-cgr.md) | `.cgr` | Local document provider |
| [Solid Edge part](edge-part.md) | `.par` | Local document provider |
| [Solid Edge sheet metal](edge-sheet.md) | `.psm` | Local document provider |
| [Solid Edge assembly](edge-assembly.md) | `.asm` | Local document provider |
| [Solid Edge draft](edge-draft.md) | `.dft` | Local document provider |
| [Solid Edge weldment](edge-weldment.md) | `.pwd` | Local document provider |
| [Autodesk Inventor part](inventor-part.md) | `.ipt` | Local document provider |
| [Autodesk Inventor assembly](inventor-assembly.md) | `.iam` | Local document provider |
| [Autodesk Inventor drawing](inventor-drawing.md) | `.idw` | Local document provider |
| [Inventor presentation](inventor-presentation.md) | `.ipn` | Local document provider |
| [Inventor iFeature](inventor-ifeature.md) | `.ide` | Local document provider |
| [Autodesk building component exchange](autodesk-exchange.md) | `.adsk` | Local document provider |
| [Autodesk Fusion design](fusion-design.md) | `.f3d` | Local document provider |
| [Fusion distributed design](fusion-archive.md) | `.f3z` | Package directory and members |
| [FreeCAD document](freecad.md) | `.FCStd` | Package directory and members |
| [OpenSCAD source](openscad.md) | `.scad` | Static record parser |
| [Rhinoceros 3DM](rhino.md) | `.3dm` | Scene graph and geometry |
| [SketchUp model and backup](sketchup.md) | `.skp`, `.skb` | Local document provider |
| [Revit project](revit-project.md) | `.rvt` | Snapshot dependency graph |
| [Revit family](revit-family.md) | `.rfa` | Local document provider |
| [Blender project](blender.md) | `.blend` | Scene graph and geometry |
| [Cinema 4D project](cinema4d.md) | `.c4d` | Local document provider |
| [Maya ASCII](maya-ascii.md) | `.ma` | Static record parser |
| [Maya binary](maya-binary.md) | `.mb` | Local document provider |
| [3ds Max scene](3ds-max.md) | `.max` | Local document provider |
