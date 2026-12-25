# Choosing an encoding

[Enhancement 4](README.md) · [Benchmark design](benchmarks-and-fixtures.md)

For a fixed store and policy, compare canonical manifest bytes plus the actual framed lengths of distinct new chunks. Count reused content once and account separately for retained dependencies. Compare group candidates as a union of references. Use strict improvement over the incumbent and a stable order for equivalent candidates. Exclude wall-clock timing from the persisted decision.

Bound range count, input size, scratch, memory and candidate work before encoding. Include small files, repeated chunks, existing compressed data, reordered members, truncated tables and no-gain cases. Verify that an unselected candidate leaves no new objects. Benchmark the full history after collection to detect locally attractive choices that retain costly dependencies.

Only consider default enablement after the [release tests](verification.md). A compression ratio for one file cannot establish the default policy.
