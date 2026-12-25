# Reusable compression experiments

[Enhancement 4](README.md) · [Current mesh ownership](../../architecture/mesh.yaml)

| Representation | Candidate | Residual or rejection test |
| --- | --- | --- |
| Containers | Reset chunking at validated physical members or extents | Copy framing, free space and gaps verbatim. Decline conflicting offsets. |
| Floating arrays | Shuffle bytes or XOR an exact reference | Preserve byte order, NaN payloads, negative zero and field masks. Reject incompatible shape or association. |
| Connectivity | Integer differences and reversible permutations | Restore source IDs, width, winding and original order. Test isolated indices. |
| Geometry | Reuse spatial cells and exact vertex records | Preserve attribute seams and original representations. Test distant and localized edits. |
| Records | Tokenize STEP or solver records into stable groups | Preserve every lexeme and delimiter, including comments and quoted references. Reject ambiguous maps. |
| Unrecognized regions | Ordinary CDC or verbatim ranges | Restore all source bytes without interpreting their meaning. |

Cross-format sharing is an experiment. Count a gain only for identical reusable bytes or a cheaper verified inverse map. Compare with the savings already obtained by ordinary content addressing. Include the cost of any retained anchor and keep reference depth flat.
