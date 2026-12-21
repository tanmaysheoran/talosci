# Electronics, fabrication and optics

[Shared implementation](../README.md) · [Name lookup](../extensions.md) · [Acceptance suite](../verification.md)

## Shared work

1. Share the sheet renderer with CAD drawings. Normalize board and schematic units explicitly. Preserve footprints, pads, layers, net IDs, source precision, handedness and board origin. Apply back-side mirroring exactly once and provide a reference marker for the viewing side.
2. Keep electrical connectivity independent of physical proximity. Assign edges only from documented net IDs, explicit junctions or validated circuit rules. Preserve hierarchical paths and local IDs. Pair artwork, drill files and project files only by evidenced relationships.
3. For optical systems use a separate surface/object tree and axis-aware layout. Preserve wavelength and length units independently; mark unknown media, coordinate breaks and disabled analysis. Stored field samples need declared positions and units. Never invoke a ray tracer, compiler, simulation or vendor script.
4. Reuse bounded S-expression, XML, and compound-document readers where applicable. Use the graph or sheet payloads with a table fallback. Preserve source display names without interpreting untrusted text as markup.

Prove this with an asymmetric two-layer board, an unconnected crossing, a shared circuit reference, a two-surface optical system and a saved monitor spectrum. Check front/back orientation and units against an independently exported drawing. For BIM see [IFC](../cad/ifc.md) and [Revit](../native/revit-project.md); for electronics simulation see [Ansys](../ansys/README.md).

**References:** [KiCad file formats](https://dev-docs.kicad.org/en/file-formats/), [Ucamco Gerber specifications](https://www.ucamco.com/en/gerber/downloads), [ngspice manuals](https://ngspice.sourceforge.io/docs.html), [Ansys Optics documentation](https://optics.ansys.com/).

## Format plans

| Format | Names and candidates | Reader approach |
|---|---|---|
| [KiCad printed circuit board](kicad-board.md) | `.kicad_pcb` | Vector sheets and layers |
| [KiCad schematic](kicad-schematic.md) | `.kicad_sch` | Vector sheets and layers |
| [KiCad project settings](kicad-project.md) | `.kicad_pro` | Snapshot dependency graph |
| [Altium PCB document](altium-board.md) | `.PcbDoc` | Vector sheets and layers |
| [Altium schematic document](altium-schematic.md) | `.SchDoc` | Vector sheets and layers |
| [Altium PCB project](altium-project.md) | `.PrjPCB` | Snapshot dependency graph |
| [Cadence Allegro board](cadence-board.md) | `.brd` | Local document provider |
| [OrCAD Capture design](orcad.md) | `.dsn` | Local document provider |
| [SPECCTRA design interchange](specctra.md) | `.dsn` | Vector sheets and layers |
| [Allegro symbol drawing](cadence-symbol.md) | `.dra` | Local document provider |
| [Gerber artwork layers](gerber.md) | `.gbr`, `.ger`, `.gtl`, `.gbl`, `.gts`, `.gbs`, `.gto`, `.gbo` | Vector sheets and layers |
| [Excellon drill data](excellon.md) | `.drl` | Vector sheets and layers |
| [SPICE circuit netlist](spice-netlist.md) | `.cir`, `.sp` | Static record parser |
| [SPICE model library](spice-library.md) | `.lib` | Static record parser |
| [OpticStudio text lens](zemax-text.md) | `.zmx` | Static record parser |
| [OpticStudio binary lens](zemax-binary.md) | `.zos` | Local document provider |
| [Lumerical FDTD project](lumerical.md) | `.fsp` | Local document provider |
