# Ansys SpaceClaim design document

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/spaceclaim-document` · **Names to test:** `.scdoc`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_spaceclaim_document.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Expect a ZIP/OPC package (unverified): require PK signature and a [Content_Types].xml part. Prove by listing release-labelled samples with a plain ZIP reader and pinning observed part names per release. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed SpaceClaim unit block: assert container_encoding=zip, part_names includes [Content_Types].xml and thumbnail_part is recorded when an image part exists.

### Reuse and related fixtures

- [STEP Part 21](../cad/step.md): Reuse the optional tessellation and part-manifest contract for a validated neutral representation. Record the actual input type.

## Scene graph and geometry

Implement `ansys::fmt_spaceclaim_document::inspect` against the pinned snapshot. Enumerate parts under archive safety caps; parse small XML property parts with DTDs disabled for title, author and release; select only a documented thumbnail relationship and validate its image type. Skip kernel geometry streams. Reader dependency: ZIP reader, hardened XML parser. Never run SpaceClaim scripts; link user-committed STEP exports as source-bound preview inputs.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `container_encoding`, `part_names`, `thumbnail_part`, `document_properties`, `spaceclaim_release`, `neutral_export_path` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/spaceclaim-document/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Display the thumbnail beside a part list; a linked STEP export opens in the CAD viewer.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `ansys::fmt_spaceclaim_document::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original scene structure, references and numeric representations independently of the display mesh. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** XML part declaring an external entity: refuse the entity, record xml_rejected, keep raw bytes and part list.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_spaceclaim_document.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
