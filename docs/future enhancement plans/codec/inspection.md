# Reader, metadata and interactive preview contract

[Build order](README.md) · [Acceptance suite](verification.md) · [Storage](storage.md)

## C2 · Rust discovery and input

1. Export a proposed `formats` module from `crates/talos-core/src/lib.rs`. Use `formats/mod.rs` for the registry, `formats/probe.rs` for ranking, `formats/report.rs` for serializable values and `formats/input.rs` for byte and reference budgets. A family `mod.rs` exports a static descriptor list. Test for duplicate IDs, undeclared aliases and accidental registration-order precedence.
2. A `FormatDescriptor` has `id`, `reader_version`, `aliases`, `roles`, `probe`, `inspect`, `preview` and `storage_policy`. ID is `family/slug`; it is independent of the serialized `ArtifactKind`. `probe(&ProbeInput) -> Evidence` must be pure and cheap. `inspect(&mut Input, &Limits)` returns a report plus a bounded selection catalog. `preview(&mut Input, &Selection, &Limits)` returns a typed payload. A missing optional provider is a normal capability result.
3. Add `TalosRepo::inspect_format_at_rev` and `TalosRepo::preview_format_at_rev` under `crates/talos-core/src/repo/storage/formats.rs`. Resolve the revision once; select an exact normalized tree entry, check mode, size and lazy availability and fetch its artifact. Resolve every dependency against that snapshot. Use `TalosRepo::read_snapshot_file` only after enforcing the allocation limit: it currently returns a full `Vec<u8>`. For larger assets spool verified content through the engine's streaming decoder into a quota-limited private file. Until that exists return `limit` with descriptor metadata. Never parse partial bytes as a complete file.
4. Bound first-pass probes to the existing 8 KiB sample. Match case-insensitive complete suffixes, longest first, then explicit filename patterns, then path context. Retain original case and spelling for references. Do not decompress, scan entire directories, call external tools or fetch lazy data in a probe. Deep inspection can validate containers and tables using a separately budgeted reader.
5. Rank candidates by validated structure, then corroborated project role, then name hint. A name alone can suggest a reader. It cannot certify its dialect. Require a unique structural or documented role match for `confirmed`; ties give `ambiguous` with sorted IDs. Unknown releases give `unsupported_version` if the family is proven. A contradictory header cancels a hint. Keep existing artifact labels stable even when the inspector distinguishes further roles. Never assign a 3D viewer to arbitrary OLE, ZIP or HDF5 bytes.

### From a leaf plan to a module

“Probe” in each plan describes the evidence needed for confirmation. Split it into a **candidate** pass using only name, path role, length and prefix, followed by a **confirmation** pass inside bounded inspection. Defer every directory walk, archive read, provider call and schema validation needing further bytes to confirmation. For a case or directory, pass the normalized snapshot prefix plus a sorted list of authorized child entries. A directory has no synthetic `Artifact`: use `content_hash: null`, a separate digest over relative paths and artifact IDs, and the sum of known child sizes.

| Function to implement | Input and responsibility | Output on incomplete evidence |
|---|---|---|
| `probe` | Read a borrowed `ProbeInput`; emit an ID, reasons, any rejected alternative and the next check. Do not keep references into the sample. | `candidate` or `unknown`; no body allocations. |
| `inspect` | Consume validated ranges or bounded provider records. Resolve references, construct typed leaf metadata and enumerate available views. Separate pure parsers from provider adapters. | Return the maximal independently verified subset and warnings. An unsupported release cannot expose fields based on guessed offsets. |
| `preview` | Accept a selector already present in the report; rebuild from the identical immutable inputs or verified cached representation. | Return unavailable for an absent capability; return invalid for contradictory dimensions. Never substitute a different analysis or configuration. |
| `storage_policy` | Describe eligibility for built-in, reversible encodings using only stable core evidence. Inspection must never write a layout. | Retain the existing policy and raw fallback. |

For a document provider, Rust owns recognition, validation, identity and representation semantics. Return a typed request describing needed inputs and permitted response types when additional records are needed. Let the optional Python adapter load the approved local reader, then validate its result in core before publishing a view. Keep commercial dependencies outside `talos-core`, `talos-py` and the default install. An agent can implement the core first using a fixture provider that returns deterministic records. Never call the Python process or an SDK while holding the repository guard.

### Snapshot references and limits

Resolve local paths relative to the referring member or snapshot file. Normalize separators and dot components once, reject escape, absolute paths, drives, remote schemes, links, duplicate normalized archive names and case collisions. Suppress external resource fetching, active XML features, executable expressions, scripts, macros and solver startup. Traverse by `(source, member, configuration)` with cycle detection; keep separate occurrence paths for repeated parts. Distinguish missing, lazy, blocked, cyclic and suppressed references. Never infer a sibling solely by basename when multiple choices exist.

Proposed initial ceilings per request: 8 KiB probe, 256 MiB materialized input, 1 GiB total verified scratch, 32 levels of references, 1,024 referenced files, 10,000 archive entries, 256 MiB expanded per member, 1 GiB expanded total, 100:1 expansion, two archive layers, 30 seconds wall time. Enforce cumulative budgets as bytes are consumed, with checked arithmetic before allocation. Cap XML depth at 64 and text records at 1 MiB. Make stricter deployment limits possible. Test each boundary and stop with `limit`; retain only independently validated facts.

## C3 · Report and transport

Example proposed response for a single triangular OBJ. All formats use this envelope. `metadata` keys belong to the leaf. Define types and units in that module's fixtures before registering it. Counts are nonnegative integers, flags boolean, identifiers strings, vectors fixed length, named collections bounded arrays with a total and optional cursor. Preserve large IDs as strings. Unknown values are `null` with a reason, distinct from zero and empty.

```json
{
  "schema": "talos.inspection.v1",
  "snapshot": "<resolved snapshot ID>",
  "path": "cad/bracket.obj",
  "content_hash": "<original byte hash>",
  "size_bytes": 32,
  "artifact_kind": "cad.obj",
  "format_id": "cad/obj",
  "candidates": ["cad/obj"],
  "confidence": "confirmed",
  "status": "ok",
  "reader": {"id": "cad/obj", "version": 1, "provider": "builtin"},
  "units": {"length": null},
  "metadata": {"vertices": 3, "faces": 1, "groups": [], "materials": []},
  "references": [],
  "views": [{"kind": "mesh", "id": "surface", "selectors": {}}],
  "warnings": []
}
```

- `confidence`: `unknown`, `candidate`, `ambiguous`, `confirmed`. `status`: `ok`, `partial`, `unavailable`, `invalid`. Include structured warning codes such as `ambiguous`, `provider_missing`, `unsupported_version`, `missing_reference`, `lazy`, `limit`, `invalid_record`, `approximate` with sanitized source/record context. Record provider release and supported dialect, source units, axis convention and any applied transform. Tag values as measured, declared, derived or estimated when the distinction matters. Never expose license details, absolute host paths or untrusted markup.
- Add owned JSON methods on `NativeRepo` via `NativeRepo::call_json`, wrap on `TalosRepository` and use one Python orchestration layer for provider selection, CLI and server. Release the repository guard before long-running conversion. In `python/talos_ci/cli/formats.py`, register `talos inspect PATH --rev HEAD [--json] [--view ID]` through `cli/main.py`. Print evidence, units, key facts, available views, missing dependencies and actionable warnings. A normal unavailable report succeeds; invalid requests, unreadable sources or requested unavailable views return a documented failure.
- Mount `python/talos_ci/server/formats.py` via `server/app.py` with the same scoped `Repository` dependency as `server/models.py`. Proposed `GET /api/repos/{repo}/formats/inspect?rev=…&path=…` and `GET /api/repos/{repo}/formats/preview?rev=…&path=…&view=…` return JSON. Validate optional `part`, `frame`, `field`, `page`, `quality` and budgets against the pinned report. Use the resolved snapshot ID for follow-up calls. Reject unknown selectors, respect hosted access before every cache hit, return 404 for missing paths, 422 for invalid selectors, 409 for unavailable views; preserve the existing authorization error policy.
- Keep `server/files.py::file_kind`, `/file`, `/mesh/preview`, `/models/analysis`, `talos mesh` and legacy plugins usable. Do not introduce a second vendor extension table in Python or TypeScript. Avoid extending the current whole-file `file()` transport for large previews.

### Optional providers and derived cache

Prefer bounded open readers. For a closed dialect, negotiate capabilities with an explicitly enabled, separately installed, locally licensed provider. Pin provider name, release, supported file versions, platform, headless availability, license terms and whether the use is allowed on a server. Never redistribute SDKs or private examples by default. Do not invoke a provider on file add, checkout, indexing or an unauthenticated request.

Use an administrator-configured executable or isolated worker, fixed argument list, a private read-only copy of approved inputs and a separate output directory. Deny network, user startup files, auto-update, linked file searches and script evaluation. Enforce CPU, memory, output and deadline limits; clean up on failure or cancellation. If a safe unattended mode is unavailable, accept only reviewed exports explicitly bound to a source hash and configuration. Validate returned JSON, dimensions, indices and image decodes like any other input. Treat timeouts, license refusal and incompatible versions as distinct capability failures.

Store **derived** reports and payloads outside immutable objects, in a proposed repository-local `.talos/workbench/format-cache/v1/`. Use a digest of repository scope, immutable source identity and path, sorted reference identities and missing states, reader/schema/provider versions, settings, selection and budgets. Include snapshot ID until complete reference discovery can be proven. Never use raw user paths as cache filenames. Deduplicate concurrent requests, write to temporary siblings and atomically rename complete entries; bound total size with eviction. Rebuild unreadable entries. Revalidate permissions and lazy states on reuse. Test changed children with an unchanged parent, switched providers, stale revisions and deletion of the entire cache.

## C4 · Payloads and interaction

Add typed methods in `web/src/core/api.ts`. In `web/src/viewers/files/FileTab.tsx`, resolve an inspection descriptor before loading full bytes; request originals only for a deliberate existing viewer, edit or download. Preserve `Registry.registerViewer` and `matchViewers` in `web/src/core/registry.ts`, registering a capability-based viewer via `web/src/plugins/index.ts`. Abort obsolete requests on revision or selector changes, ignore stale responses and dispose geometry, textures and event handlers on unmount. Fall back to existing file handling for old servers and the static demo.

Introduce a separate descriptor resource and matcher for inspection previews. Existing `FileResource` requires full `FileData`; never pass an empty placeholder to an existing viewer. Use the legacy matcher only after loading the original file. Keep lock, branch, role and dirty-edit checks in `FileTab`. Add a test that a successful preview issues no `/file` download and that choosing the old source viewer issues exactly one.

Use a discriminated response with `schema`, `snapshot`, `path`, `view`, `kind`, `selection`, `payload`, `warnings`. An example `mesh` response for the OBJ above:

```json
{
  "schema": "talos.preview.v1",
  "snapshot": "<resolved snapshot ID>",
  "path": "cad/bracket.obj",
  "view": "surface",
  "kind": "mesh",
  "selection": {},
  "payload": {
    "positions": [0, 0, 0, 1, 0, 0, 0, 1, 0],
    "indices": [0, 1, 2],
    "source_face_ids": ["1"],
    "bounds": [[0, 0, 0], [1, 1, 0]],
    "original_triangles": 1,
    "sampled": false,
    "length_unit": null
  },
  "warnings": []
}
```

Verify triples, index ranges and per-primitive ID cardinality before constructing a GPU buffer. For an assembly, supply one `definitions` map and `occurrences` array keyed by path; a transform is 16 finite numbers in column-major order mapping local column vectors to the parent frame. For a field, include the displayed mesh ID, field association, component names, tuple count and validity mask. Keep requested time and frame ID separate. Validate the mesh reference before painting values. For every view include the reader version in cache identity and retain its original source mapping for selections.

| Payload | Data to validate and deliver | Interaction and accuracy |
|---|---|---|
| `mesh` / `points` | Finite coordinates, checked triangle indices or point IDs, bounds, axis, units, optional normals/colors, source IDs and sample counts | Orbit, fit, pick and isolate. Default 40,000 triangles, maximum 200,000; cap points at 200,000. Use local origins for large coordinates. Report decimation and preserve source bounds separately. |
| `assembly` / `graph` | Directed edges, occurrence IDs, definition IDs, parent-relative matrices and status. Bound visible nodes to 1,000 per page. | Expand tree, select and hide instances or inspect dependencies. Preserve repeated occurrences, disconnected components and suppressed references. Provide a keyboard-accessible outline. |
| `sheet` / `path` | Validated lines, arcs, polygons, text and layer/page IDs, or a sanitized raster under 16 megapixels. Limit vector segments to 100,000 per view. | Pan, zoom, switch sheets/layers and pick marks. Label flattened, cached and image-only views. Render primitives; never embed raw vendor HTML or SVG. |
| `field` | Mesh identity, frame/time, variable, components, point/cell association, source units, validity mask, samples and extrema scope | Switch field and frame, inspect values and legend. Avoid interpolation across missing IDs or material boundaries. Keep stress location and component explicit. |
| `series` / `table` | Typed columns, record IDs, units, gaps and totals; cap each response at 2,000 rows or 10,000 plotted samples | Filter, sort and select ranges, show extrema-preserving samples, expose source record values, paginate without dropping duplicate keys. |

Keep response JSON under 16 MiB; lower detail or paginate before serialization. Keep an accessible summary, loading, retry, empty, error and unsupported states. Never fill missing geometry with a synthetic model. A thumbnail is a fallback with provenance. A full implementation must demonstrate the leaf's interactive action on a verified fixture.
