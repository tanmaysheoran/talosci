# Shared format families

[Handoffs](README.md) · [Experiments](../../codec/storage.md)

- [FreeCAD](../../codec/native/freecad.md), F3Z and other archives can share physical segmentation. Check member roles and checksums independently. Reordered directories and changing compression settings must still restore exactly.
- [STEP](../../codec/cad/step.md) and [IGES](../../codec/cad/iges.md) need source labels, locations and units. Preserve every textual residual when testing renumbering. Distinguish tessellation quality from display simplification.
- [OBJ](../../codec/cad/obj.md), [PLY](../../codec/cad/ply.md) and [GLB](../../codec/cad/glb.md) need indexed attributes. Preserve separate UV and normal indices, alpha, material assignments and vertex color encoding. Exercise seams and malformed accessors.
- [HDF5](../../codec/cfd/hdf5.md), [CGNS](../../codec/cfd/cgns.md), [VTK](../../codec/cfd/vtk-legacy.md) and solver files can share bounded array handling once association, precision and byte order are known.
- [FEA decks](../../codec/fea/README.md) can share tokenization and integer connectivity experiments. Preserve continuations, external reference spelling, comments, implicit values and original node order.
