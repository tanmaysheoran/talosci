# Architecture and ownership

[Enhancement 4](README.md) · [Inspection contract](../codec/inspection.md)

Resolve a file against a pinned tree or the bytes guarded by the ingest operation. A bounded, deterministic probe identifies possible structures. A format adapter validates a candidate, reports stable evidence and exposes one or both of these independent views:

- Ordered physical ranges, data types, dependencies and reversible transformations for a storage candidate. The planner must be able to discard the entire candidate without changing the repository.
- Scene objects, instances, material assignments, fields and source identifiers for inspection. A missing provider can limit this view. A view cannot change the storage identity, merge policy or checkout dependencies.

Talos Core owns layout validation, detection, reconstruction and identity. Bindings transport typed reports. The server enforces access before resolving cached results or their dependencies. Workbench manages selection, detail, appearance, cancellation and GPU resources. The disposable cache key includes repository scope, immutable source and referenced identities, availability, reader version, quality and selectors.

Use an 8 KiB probe for path, role, prefix and size. A container directory or shader graph requires a second bounded pass. Rank structural evidence above names. Unknown versions remain visible with their limitations. Prefer an explicit ambiguous result when two adapters can explain a file. Never run scripts, macros, expressions, embedded plugins or solvers during inspection.
