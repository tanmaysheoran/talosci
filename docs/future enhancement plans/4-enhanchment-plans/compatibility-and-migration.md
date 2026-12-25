# Compatibility and recovery

[Enhancement 4](README.md) · [Storage contract](../codec/storage.md)

**Decision, 2026-12-25:** `adaptive-streams-v1` was added without support for older clients, because Talos had no outside users. Clients released before it can't read files stored this way. It has no migration, because `codec.adaptive` never rewrites stored layouts and every earlier layout still decodes. The rules below apply again once other people rely on Talos.

First exercise the existing raw decoder with noncanonical boundaries across client versions. Preserve historical STL, UGRID and flat polyMesh layouts. A content hash may have different locally selected layouts. Validate the chosen remote representation and its complete chunk closure before acknowledging it.

Transfer batching advertises a transport capability. A new layout needs explicit reader support along every path, including native remotes, hosted peers, archives and lazy fetch. Keep a new writer disabled until old peers can decline safely or receive a proven compatible representation. Never silently replace a referenced layout during inspection.

For a schema or rewriting migration, back up the object store and index consistently, record the pre-migration graph and verify a restore into a separate location. Cover interruption before and after index publication, fsck, GC, concurrent access, backup recovery, failed disk writes and unknown layout versions. Leave the original usable until the replacement passes independent verification.
