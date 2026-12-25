# Future enhancement plans

Start with the [concise backlog](../FUTURE_ENHANCEMENTS.md) for priorities and delivery status. For hosted transfers, see the [deployment guide](../DEPLOYMENT.md#testing-hosted-batch-transfers) and [benchmark methods](../../research/benchmarks/transfer_study/README.md). The plans below cover areas with outstanding design or qualification work.

| Area | Start here | Find a specific task |
|---|---|---|
| CAS power-loss durability | [Enhancement 2, P0-01](../../enhancement%20plans/2.md) | [Build order](../../enhancement%20plans/2.md#16-implementation-sequence), [failure tests](../../enhancement%20plans/2.md#12-deterministic-verification) and [crash qualification](../../enhancement%20plans/2.md#13-linux-crash-and-remount-qualification) |
| OpenFOAM mesh history and merging | [Enhancement 1.0 handoff](../../enhancement%20plans/1.md) | [Build order](../../enhancement%20plans/1.md#14-implementation-sequence), [verification](../../enhancement%20plans/1.md#15-verification-matrix) and [performance follow-up](../../enhancement%20plans/1.md#16-performance-handoff) |
| Engineering file support | [Codec design and build order](codec/README.md) | [Extension, filename and collision index](codec/extensions.md) |
| Adaptive storage and engineering previews | [Enhancement 4](4-enhanchment-plans/README.md) | [Delivery sequence](4-enhanchment-plans/implementation-sequence.md), [release tests](4-enhanchment-plans/verification.md) |

## How to take a task

1. Read [AGENTS.md](../../AGENTS.md) and [the architecture registry](../ARCHITECTURE.yaml). Check the relevant subsystem inventories against the current checkout.
2. Open the area's common guide, the family guide and the individual plan. Start with the first unmet prerequisite. A proposed path names a file to create if it is still absent.
3. Attach the format ID, evidence for supported versions, fixture provenance and acceptance results to the implementation review. A successful storage round trip alone says nothing about preview fidelity.
4. Keep the registry accurate after every change. Record only delivered behavior as implemented. Preserve proposal dates and stable IDs when recording completion.

For a new enhancement area, add a sibling directory with a `README.md` covering shared interfaces, dependencies, rollout and verification. Give each independently implementable unit a linked Markdown file with its own fixtures and failure cases. Keep common rules in one place and provide links back to them.
