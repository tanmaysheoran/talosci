# Enhancement 4: adaptive storage and engineering previews

Approved design · 2026-12-25 · [Enhancement index](../README.md) · [Format catalog](../codec/README.md) · [Current support](../../../docs-site/src/content/docs/reference/formats.md)

A repository should restore any revision on an offline machine with no engineering software installed. A reviewer should be able to tell which material, shape or result the application actually read, how much detail is displayed and where data is missing.

This directory describes the target and its acceptance tests. Check the [registry](../../ARCHITECTURE.yaml) and current support page for delivered behavior. A reader, an appearance channel and a storage optimization qualify independently.

| Decision | Specification |
| --- | --- |
| Boundaries between adapters, storage and scene data | [Architecture](architecture.md) |
| Ingestion and reconstruction | [Planner](adaptive-codec.md), [layouts](stream-layouts.md), [primitives](compression-primitives.md), [cost model](selection-and-cost-model.md) |
| Mixed clients and recovery | [Compatibility](compatibility-and-migration.md) |
| Workbench fidelity | [Rendering](rendering/README.md) |
| Native files, exchange formats and solver output | [Format handoffs](formats/README.md) |
| Rollout and measurement | [Order](implementation-sequence.md), [fixtures](benchmarks-and-fixtures.md), [verification](verification.md) |

Keep recognition evidence, name collisions and dialects in the [existing catalog](../codec/extensions.md). Add a catalog entry when new evidence justifies a new name. Keep application-specific encoders out of the CLI, HTTP service and browser.
