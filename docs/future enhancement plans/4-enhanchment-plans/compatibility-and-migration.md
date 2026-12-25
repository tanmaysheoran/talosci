# Compatibility and recovery

[Enhancement 4](README.md) · [Storage contract](../codec/storage.md)

First exercise the existing raw decoder with noncanonical boundaries across client versions. Preserve historical STL, UGRID and flat polyMesh layouts. A content hash may have different locally selected layouts. Validate the chosen remote representation and its complete chunk closure before acknowledging it.

Transfer batching advertises a transport capability. A new layout needs explicit reader support along every path, including native remotes, hosted peers, archives and lazy fetch. Keep a new writer disabled until old peers can decline safely or receive a proven compatible representation. Never silently replace a referenced layout during inspection.

For a schema or rewriting migration, back up the object store and index consistently, record the pre-migration graph and verify a restore into a separate location. Cover interruption before and after index publication, fsck, GC, concurrent access, backup recovery, failed disk writes and unknown layout versions. Leave the original usable until the replacement passes independent verification.
