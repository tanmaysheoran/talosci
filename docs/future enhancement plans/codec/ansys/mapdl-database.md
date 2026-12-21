# Mechanical APDL binary database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mapdl-database` · **Names to test:** `.db`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mapdl_database.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Exclude SQLite and unrelated compound documents. Validate the versioned Ansys standard header, record framing and byte order; confirm the database role by its documented file identifier. A shared header is insufficient.
2. **Disambiguate.** Include competing fixtures from [Patran database](../fea/patran-db.md). Keep ties ambiguous.
3. **Write the positive test first.** Maintainer-saved one-element SOLID185 model: assert jobname, ansys_release and units_system match the recorded session values.

### Reuse and related fixtures

- [Mechanical APDL CDWRITE coded database archive](../ansys/mapdl-cdb-archive.md): Reuse verified NBLOCK/EBLOCK interpretation for any confirmed coded database or embedded blocks.
- [Mechanical APDL structural or coupled-field results](../ansys/mapdl-structural-results.md): Share validated MAPDL record framing only where confirmed. Check file-specific identifiers and pointer schemas before accessing data.

## Local document provider

Implement `ansys::fmt_mapdl_database::inspect` against the pinned snapshot. Decode the standard header only: file unit, format, write time and date, units code, release, jobname, product, title and subtitle. Never RESUME in MAPDL. Suggest a committed CDWRITE .cdb for mesh preview. Record and stop on compressed records or 64-bit integer variants.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `ansys_release`, `jobname`, `product_name`, `units_system`, `title`, `write_timestamp`, `byte_order`, `file_unit` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mapdl-database/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a header card and link verified same-run .cdb or .rst previews in the same folder.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_mapdl_database::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** SQLite file named model.db: routed to generic handling and never claimed by this plan.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mapdl_database.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
