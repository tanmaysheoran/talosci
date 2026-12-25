# Materials and textures

[Rendering](README.md) · [Format evidence](../formats/README.md)

Preserve explicit face, vertex, body and occurrence colors, opacity, material assignments and available physical properties. Resolve inheritance according to the source dialect. Keep authored appearance separate from physical material and derived review colors. Use neutral shading when the source supplies no reliable color. Distinguish STL attribute conventions before decoding them.

For supported scenes, keep UV seams, base color, normal, emissive and metallic/roughness channels with the correct color spaces. Bound decoded texture memory. Restrict image reads to validated resources of the pinned scene. Block paths that escape the snapshot, remote URLs and active content. A failed texture must leave a useful color or neutral fallback with an explicit missing-resource indication.

Test a two-material scene, transparent surfaces, packed and missing images, mirrored transforms, unsupported procedural nodes and the return from a heatmap to original appearance. Verify that ordinary rendering does not overwrite comparison controls.
