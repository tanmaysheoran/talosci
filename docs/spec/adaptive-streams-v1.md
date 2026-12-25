# `adaptive-streams-v1` storage format

A layout that stores a file as separated, optionally unpacked and rearranged streams. Talos considers it for STEP files by default and for every file when `codec.adaptive` is `true`. It is used only if it costs less than ordinary storage, or at most 1% more on a first save. Design notes and safety limits are in [`docs/architecture/storage.yaml`](../architecture/storage.yaml).

## Guarantees

1. **Exact restoration.** The rebuilt bytes always match `content_hash`, the BLAKE3 hash of the original file. Talos checks this when it stores the layout and on every read.
2. **Independent identity.** The layout is keyed by content hash and never changes an artifact, tree or snapshot ID.
3. **Deterministic layouts.** The same bytes, store contents and Talos version give the same layout at any thread count.

## Layout object

```json
{
  "type": "layout",
  "schema_version": 1,
  "content_hash": "…",
  "size_bytes": 2084171,
  "encoding": "adaptive-streams-v1",
  "recipe":  {"chunk_count": 1, "size": 11874},
  "framing": {"chunk_count": 2, "size": 158201},
  "content": {"chunk_count": 96, "size": 25911440},
  "chunks": [{"hash": "…", "offset": 0, "size": 11874}]
}
```

`chunks` lists the recipe, framing and content chunks in that order. Offsets restart at zero in each stream, and ranges must be contiguous. A chunk holds 1 byte to 4 MiB. The recipe holds 1 byte to 16 MiB and framing holds at most 256 MiB. Chunk hashes cover the stored bytes, after any rearrangement and before Zstandard framing.

## Recipe

Lengths are minimal unsigned LEB128 integers and never zero.

| Field | Encoding |
|---|---|
| Segment count | varint |
| Segments, in file order | see below |
| Chunk forms | one byte per content chunk |

| Segment | Bytes | Output |
|---|---|---|
| Framing | `0`, length | Copy from the framing stream |
| Content | `1`, length | Copy from the content stream |
| Deflate | `2`, profile, raw length, packed length | Compress content bytes into a raw DEFLATE stream |
| References | `3`, base, text length, numbers length, output length | Put numbered references back into text |
| Base64 | `4`, raw length | Encode content bytes as Base64 text |

Segments must use up both streams and produce exactly `size_bytes`. A Deflate segment holds at most 256 MiB of raw bytes, and its packed length is at most `raw + raw / 8 + 64`.

**References.** The text comes from the content stream and the numbers from framing. Each byte `0x01` in the text stands for one reference, written as `#` and a decimal number without leading zeros, from 1 to 10¹⁸ − 1. The numbers are zigzag varints, one per reference:

- A reference followed by optional spaces and `=` defines an entity. Its number is the previous definition plus the stored value.
- Any other reference is the latest definition minus the stored value.

The base is the latest definition before the segment, or 0. Unlike the lengths, it may be zero. The numbers and output lengths are at most 256 MiB each, and the output is at most 19 times the text.

**Base64.** The standard alphabet with `=` padding and no line breaks (RFC 4648, section 4).

**Profile.** Bits 0–3 hold the zlib level, 1 to 9. Bit 4 selects memory level 9 instead of 8. Every other setting is fixed: window bits −15 and the default strategy. The output must match zlib 1.4. Talos has its own encoder for this. Tests compare it with the zlib bundled in `libz-sys` 1.1.33 and with recorded hashes.

**Chunk form.** `0` leaves the chunk unchanged. Otherwise the byte is a record width of 4, 8, 12, 16 or 24, plus 1 if differences are used. Whole records are split into one plane per byte position. With differences, each plane stores every byte minus the previous one, modulo 256. An incomplete last record stays unchanged at the end.

## Reading

1. Validate the layout, then read and parse the recipe. Reject unknown codes, bad lengths and uncovered bytes.
2. Read content chunks and undo each chunk's form.
3. Produce the segments in order and hash the output.
4. Publish the file only if the hash matches `content_hash`.
