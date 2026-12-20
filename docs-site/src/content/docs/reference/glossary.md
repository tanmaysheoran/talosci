---
title: Glossary
description: Definitions of the terms used across the TalosCI documentation.
sidebar:
  order: 7
---

**Artifact** — A stored file entry: file kind, size, content hash and semantic metadata. A path in a tree resolves to an artifact.

**ATR unit** — Aerodynamic Testing Restrictions compute attribution units used for motorsport budgets. Recorded in the audit ledger and checked by gates.

**Audit ledger** — A local SQLite ledger whose rows are hash-chained. `talos audit verify` recomputes the chain to detect inconsistencies.

**Chunk** — A content-addressed unit of stored bytes. Chunk identity is the BLAKE3 hash of its bytes before outer storage compression.

**Codec** — The reversible transform that lets Talos reconstruct a file from chunks (for example `mesh-cells-v1` or `raw-cdc`).

**Derivation** — The record of a pipeline stage execution: its inputs, parameters, worker, outputs, metrics, actor and compute cost.

**Gate** — A regression check in `talos.yaml` that evaluates an assertion against stage metrics and a baseline, with `fail` or `warn` severity.

**Lazy artifact** — An artifact declared in a snapshot whose working-tree file can remain unmaterialized until needed. `talos hydrate` brings it back.

**Layout** — The recipe that maps an artifact to its chunks and decoder. Different layouts can reconstruct the same file bytes.

**Profile** — A named set of pipeline values in `talos.yaml` resolved through `@profile.<key>` references when `talos run --profile` is used.

**Raw CDC** — The universal content-defined chunking storage path (`raw-cdc`) that needs no format knowledge.

**Selector** — A `#section` suffix on a YAML path used to narrow the cache-key input while keeping the whole file as provenance.

**Snapshot** — An immutable revision with parents, a tree, author, message and references to derivations and gates. Branches point to snapshots.

**Tree** — The map from repository paths to artifacts for one snapshot.

**Working tree** — Your ordinary files on disk. Editing a file does not change a staged snapshot until you run `talos add` again.
