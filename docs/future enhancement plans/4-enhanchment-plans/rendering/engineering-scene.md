# Scene and properties

[Rendering](README.md) · [Materials](materials-and-textures.md) · [Results](simulation-fields.md)

Define scene objects by source identity within a revision, instance path and configuration. Keep reusable geometry definitions separate from occurrences and their transforms. Each primitive carries source mappings, bounds, material assignment and optional channels. A property includes its name, typed value, unit, provenance and availability. Validate finite transforms, reference acyclicity and index domains.

Expose an outline alternative to picking. Select a body, face or occurrence, show the corresponding properties, then isolate it. Keep the selection when changing display mode or detail where a verified correspondence exists. Otherwise clear it with an explanation. Preserve the distinction between mesh-derived analysis, authored dimensions and solver results.

Review two differently colored occurrences, a repeated node name, a hidden part, an unknown unit and a partially available assembly. A cached thumbnail or external export must identify its provenance.
