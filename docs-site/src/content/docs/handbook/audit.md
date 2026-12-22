---
title: Audit & agents
description: How the hash-chained audit ledger records provenance and compute attribution, and how the guarded MCP server exposes engineering operations to agents.
sidebar:
  order: 15
---

A derivation records which inputs produced a result. The local audit ledger records events in sequence, including the actor and compute attribution. Events can carry solver identity, wall time, CPU core-hours, mesh cells and Aerodynamic Testing Restrictions (ATR) units.

Each ledger row includes a link to the previous hash. `talos audit verify` recomputes the chain to detect inconsistencies. A valid chain checks internal consistency. It does not establish that the physical model or its assumptions were correct.

## What an agent can do

The Model Context Protocol server exposes engineering operations over stdio or HTTP. An assistant can inspect two snapshots, trace an output, explain failed gates, propose sweeps and generate reports. Aero, legality and lap-time details appear when the matching plugins are installed. Protected branches restrict direct changes. A separate `budgets.agent_max_atr_units` limit bounds agent compute.

```bash
talos audit summary
talos audit verify
talos mcp serve --transport stdio --repo .
```

<span class="source-note">crates/talos-core/src/audit/mod.rs · python/talos_ci/{mcp_server,protection.py}</span>
