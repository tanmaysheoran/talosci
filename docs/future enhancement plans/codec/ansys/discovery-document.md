# Ansys Discovery document

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/discovery-document` · **Names to test:** `.dsco`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_discovery_document.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Encoding unverified: probe ZIP/OPC, CFB and opaque signatures on release-labelled Discovery saves and pin the observed one. Separate from .scdoc by extension plus content-type part names once both are pinned. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** For a licensed single-body save, assert that the detected container type matches the expected encoding and repeat inspection returns identical properties.

## Scene graph and geometry

Implement `ansys::fmt_discovery_document::inspect` against the pinned snapshot. When ZIP is proven, list parts under spaceclaim-document caps and extract thumbnail and XML properties; otherwise report only a verified signature. Embedded simulation results and materials stay opaque. Reader dependency: ZIP reader, hardened XML parser. Never launch Discovery or its scripting.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `container_encoding`, `header_signature`, `part_names`, `thumbnail_part`, `discovery_release` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/discovery-document/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a package part to inspect its saved properties and thumbnail. Offer a geometry view only for an approved, explicitly linked model export.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `ansys::fmt_discovery_document::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original scene structure, references and numeric representations independently of the display mesh. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Truncated ZIP lacking a central directory: classify corrupt_archive and emit no partial part list.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_discovery_document.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
