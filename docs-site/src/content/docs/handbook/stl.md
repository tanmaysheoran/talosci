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

The decoder reverses those transformations and checks the original hash. The default encoder falls back to raw when the uncompressed codec payload isn’t smaller or the trial fails. The viewer reads the surface and any supported face colors without reconstructing the original triangle order.

## Optional GPU ranking

An enabled [CUDA or Vulkan plugin](/handbook/compute/) can sort distinct vertices and return ranked faces. Talos checks every face against its original coordinates and rotation. It numbers the vertices again inside each cell, so a change elsewhere in the file can shift every global rank without changing that cell’s bytes. Read the [paper and diagrams](https://lackofabetter.work/technical-papers/gpu-stl/) or [compare 23 revisions](https://talosci.com/research/gpu-stl/).

## Inspect a large model

In a live Workbench, **Auto** requests a small preview first and adds detail while you look around. Targets are 50,000, 250,000 and one million triangles, followed by the full surface when it fits. Changing the detail keeps the current camera. **Standard** and **High** stop at the corresponding intermediate targets. Choose **Original** to request all triangles. The server limit is two million triangles per binary preview, and devices can set a lower budget shared between comparison views.

Reduction collapses edges on the surface. A narrow gap between sheets stays open, and disconnected parts stay separate. If the next safe surface exceeds the requested budget, Workbench can try a larger tier or retain the previous view. The triangle counts distinguish a reduced view from the complete mesh. For STEP and IGES, Original means the entire tessellation at your chosen quality.

**Source colors** uses supported face attributes, including a `COLOR=` header or consistent VisCAM flags. Choose **Neutral** to examine shape without the colors. An STL color is a display hint; it cannot identify a material grade or a simulation result.

On the 101,136-triangle test wing, shuffling triangles reused 100% of GEOM cells. A local edit reused 93.8%, but a full flap change reused only 28.6%. These percentages count cells, not bytes.

<span class="source-note">docs/spec/mesh-cells-v1.md · crates/talos-core/src/mesh/{canon,segment,cell,aux,ord,head}.rs</span>
