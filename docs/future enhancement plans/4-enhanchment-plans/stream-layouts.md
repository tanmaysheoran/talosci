# Physical layout and logical streams

[Enhancement 4](README.md) · [Existing storage gates](../codec/storage.md)

Start with ordered ranges of original bytes. A raw layout can represent alternate boundaries when every offset, length, chunk and the final hash validate. Cover headers, gaps, compressed payloads, tables, padding and trailers exactly once. Never assume a reserialization recreates the original application file.

A future `adaptive-streams-v1` layout is justified only by an approved transformation that cannot use existing representations. Specify bounded stream counts, versioned transforms, checked lengths and offsets, direct chunk references and a finite ordered reconstruction map. Define how logical streams rejoin interleaved source bytes. Keep no pointers to a mutable file, another layout, a network resource or a provider. No executable transform descriptions.

Ship the CPU reader and negative fixtures before any writer. Accept a manifest only after validating exact output coverage, references and all allocation sizes. Check both vector and streaming reconstruction against the complete source hash through EOF. Treat an unknown required transform as an unsupported layout.
