---
title: STL · Mesh cells
description: How mesh-cells-v1 separates canonical triangle geometry from presentation details and restores the exact STL bytes.
sidebar:
  order: 6
---

A binary STL stores a list of triangles. Re-export the same part and the CAD tool may change their order, starting vertices and stored normals. `mesh-cells-v1` separates the shape from those presentation details.

## Make the same triangle recognizable

Talos maps every 32-bit floating-point coordinate to a reversible integer order. It interleaves the X, Y and Z bits into a Morton key so nearby points often sort near each other. Of the three cyclic starts, it chooses the smallest key sequence. It preserves winding: ABC and BCA can match, but ACB reverses the face.

It sorts the triangles, then cuts spatial cells at content-defined boundaries, normally between 1,024 and 16,384 triangles. A local edit can leave entire distant cells identical. Repeated triangles retain their multiplicity.

## Four streams put the file back together

**GEOM** — One chunk per cell stores the local vertex table and triangle indices. Differences, variable-length integers and byte grouping make nearby values cheaper to compress.

**AUX** — Records how to undo each rotation, the attribute words and the exact bit differences between predicted and original normals. Trivial data can be implicit.

**ORD** — Maps canonical triangles to their destination slots in the source file. If the input was already in that order, the mapping is implicit.

**HEAD** — Preserves the 80-byte header, declared triangle count and any trailer bytes.

The decoder reverses those transformations and checks the original hash. The encoder falls back to raw when the uncompressed codec payload isn’t smaller or the trial fails. A preview can read just GEOM and simplify the surface. That preview cannot replace the original.

On the 101,136-triangle test wing, shuffling triangles reused 100% of GEOM cells. A local edit reused 93.8%, but a full flap change reused only 28.6%. These percentages count cells, not bytes.

<span class="source-note">docs/spec/mesh-cells-v1.md · crates/talos-core/src/mesh/{canon,segment,cell,aux,ord,head}.rs</span>
