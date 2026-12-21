# Ansoft Maxwell legacy project candidate

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/maxwell-legacy` · **Names to test:** `.mxwl`, `.max`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_maxwell_legacy.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check a legacy Maxwell .mxwl export first. The .max alias is unverified and conflicts with 3ds Max. Require a Maxwell design class and provenance before accepting any Ansoft-style block syntax. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Include competing fixtures from [3ds Max scene](../native/3ds-max.md). Keep ties ambiguous.
3. **Write the positive test first.** Hand-authored minimal Ansoft block file named .max: assert owner_verified=false and design_names parsed.

### Reuse and related fixtures

- [Ansys Electronics Desktop project](../ansys/aedt-project.md): Reuse the nested block parser only after a release-specific grammar check.

## Snapshot dependency graph

Implement `ansys::fmt_maxwell_legacy::inspect` against the pinned snapshot. Reuse aedt-project parsing after acceptance; prove the claim by obtaining an owner-supplied Maxwell .max and recording producer, version and grammar. No evidence yet that Maxwell writes .max.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `ansoft_version`, `design_names`, `owner_verified` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/maxwell-legacy/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show the design list as in aedt-project.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `ansys::fmt_maxwell_legacy::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** 3ds Max scene with D0CF11E0 magic: routed away.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_maxwell_legacy.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
