# Blender

[Handoffs](README.md) · [Blender dialects](../../codec/native/blender.md)

Check header, pointer width, byte order, schema and block lengths for supported BLEND versions. Treat numbered backups as candidates with the same content checks. Bound any decompression separately. Never dereference a saved address on the host or run embedded Python.

Map object transforms, collection membership, material slots and texture assignments to the scene. Keep a linked library dependency separate from packed content. Report unsupported procedural nodes or modifiers, and identify the source of baked geometry.

Test one packed texture, one missing external image, repeated instances, renamed backups and a truncated block. For storage, compare byte-preserving physical blocks with ordinary CDC over repeated saves. Validate restored bytes with plugins and Blender absent.
