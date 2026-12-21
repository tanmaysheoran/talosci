# Tecplot binary PLT

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/tecplot-plt` · **Names to test:** `.plt`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_tecplot_plt.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check #!TDV version signature, byte-order marker and supported release; exclude plot scripts.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two time zones sharing coordinates retain two different value arrays.

### Reuse and related fixtures

- [Tecplot ASCII](../cfd/tecplot-ascii.md): Map compatible zone, variable and style keys to a common catalog.

## Indexed result reader

Implement `cfd::fmt_tecplot_plt::inspect` against the pinned snapshot. Use documented PLT records or optional TecIO to read zone headers, coordinate variables, shared connectivity and solution time. Load selected arrays only.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `binary_version`, `zones`, `variables`, `connectivity_sharing` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/tecplot-plt/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Isolate a zone and map a chosen variable to its mesh.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `cfd::fmt_tecplot_plt::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An invalid sharing reference blocks that zone.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_tecplot_plt.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
