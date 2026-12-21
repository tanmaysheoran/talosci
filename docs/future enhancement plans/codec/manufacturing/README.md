# Manufacturing, additive packages and machine instructions

[Shared implementation](../README.md) · [Name lookup](../extensions.md) · [Acceptance suite](../verification.md)

## Shared work

1. Split design geometry, sliced contours and machine commands into separate roles. Map object definitions to build placements, slice records to layer heights and decoded path segments to exact source instructions. Never infer a manufacturable toolpath from model geometry.
2. Share bounded archive mechanics with [FreeCAD](../native/freecad.md). Validate relationships inside each package before reading embedded geometry or images. Preserve raw member names and unknown slicer payloads. A ZIP entry order change must not alter the interpreted arrangement.
3. Implement a passive machine-state reader with explicit units, coordinate mode, active plane, tool, offsets and feed state. Emit line and validated arc segments with source record, known start/end, extrusion state and unresolved flags. Keep an unknown state after unsupported transforms. Never run macros, send commands to a device or claim collision safety or cycle-time accuracy.
4. Provide a layer or sequence scrubber, rapid/cut/print filters and selected-source inspector. Downsample only within contiguous same-tool spans and retain known extrema. Use a source table when a dialect cannot yield motion.

Test a mixed absolute/relative path, a unit switch, an interrupted program, two build instances and a deliberately external package relationship. For STEP-NC reuse [STEP](../cad/step.md) entity scanning and distinguish AP238 by schema.

**References:** [3MF specifications](https://3mf.io/spec/), [LinuxCNC G-code](https://linuxcnc.org/docs/stable/html/gcode/g-code.html), [Prusa binary G-code](https://github.com/prusa3d/libbgcode), [MakerBot file types](https://support.makerbot.com/s/article/File-Types), [FlashForge GX sample implementation](https://github.com/ronoaldo/FlashforgeFinderIntegration/blob/master/plugins/GXWriter/gx.py). Verify dialects against actual machine exports before enabling interpretation.

## Format plans

| Format | Names and candidates | Reader approach |
|---|---|---|
| [3D Manufacturing Format](3mf.md) | `.3mf` | Package directory and members |
| [Additive Manufacturing File](amf.md) | `.amf` | Package directory and members |
| [Text CNC and additive G-code](gcode.md) | `.gcode`, `.gco`, `.nc`, `.ngc`, `.cnc`, `.tap` | Layers and motion |
| [Binary G-code](bgcode.md) | `.bgcode` | Layers and motion |
| [SLC slice contours](slc.md) | `.slc` | Layers and motion |
| [Common Layer Interface](cli.md) | `.cli` | Layers and motion |
| [FlashForge GX](flashforge-gx.md) | `.gx` | Layers and motion |
| [MakerBot print package](makerbot.md) | `.makerbot` | Package directory and members |
| [STEP-NC machining exchange](step-nc.md) | `.stpnc`, `.p21`, `.stp`, `.step` | Layers and motion |
