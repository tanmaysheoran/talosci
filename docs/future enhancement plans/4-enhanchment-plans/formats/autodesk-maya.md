# Autodesk Maya

[Handoffs](README.md) · [ASCII](../../codec/native/maya-ascii.md) · [Binary](../../codec/native/maya-binary.md)

For MA, separate literal commands, strings, namespaces, node attributes and references with bounded records. Preserve source text and escapes. For MB, validate chunk families and sizes before attempting a supported dialect. Unknown records remain opaque. Never evaluate MEL, Python, expressions, plugins or project startup files.

Test a transform hierarchy with two shape instances, different per-face materials, multiple UV sets and an external image. Include a misleading command inside a comment, an unsupported shader and a cyclic reference. Compare the static source shape to an approved exported reference; distinguish a baked result from an evaluated rig. Retain object paths in the selection panel.

Validate caches and animation exports by their own schemas and time bases. Missing dependencies should leave inspectable objects and supported material channels available.
