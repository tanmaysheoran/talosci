# Ingestion policy

[Enhancement 4](README.md) · [Cost model](selection-and-cost-model.md)

Review `TalosRepo::stage_paths`, the polyMesh group preparation, `TalosRepo::ingest_bytes_with_policy` and `mesh::encode_file` together. Also exercise byte ingestion by import, stash and merge callers. Keep the public add controls and the default compatibility policy.

1. Resolve forced raw, explicit options, repository defaults and grouped candidates before generic candidates. A valid group plan owns its selected streams. Reject incoherent or incomplete groups.
2. Confirm an existing effective layout before reuse. A rename or alias must restore independently of new recognition results. Keep the original kind, metadata and serialized artifact contract.
3. Admit only adapters with bounded structural evidence and a supported version. Construct candidate boundaries without writes. Apply deterministic work limits and compare the cheapest valid candidate with the ordinary representation.
4. Verify losslessness and revalidate inputs before publication. Persist the selected chunks, layout, artifact and index mapping through the engine, then stage. Return ordinary raw storage for benign ineligibility or lack of savings. Propagate storage and integrity failures.

Regression: ingest identical bytes through two suffixes and a force-raw operation. Check content, effective layout, unchanged re-add, merge behavior and prior history under every configuration.
