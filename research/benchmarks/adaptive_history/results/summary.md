# Adaptive archive history qualification: phase-one release

**Correctness passed; storage qualification failed (exit 2).** The rebuilt Talos release passed both offline unit tests, all 90 restore observations (each checked through forced checkout and historical read), and 18 native fsck checks with no errors or deferred records. All layouts retained the raw-cdc wire encoding. Both 3MF byte-identical controls staged nothing and added zero retained bytes.

Three alternating pairs per model, Talos 0.3.0, Python 3.13.5, zlib 1.3.1, Linux ext4, two Rayon threads, and OPENBLAS_NUM_THREADS=1. All seven local public originals (13,475,234 bytes) matched the pinned SHA-256 and Git blob digests. No files were downloaded during verification.

Native SHA-256: `055fbc6d46945e7e3b412d966f4e51f15f5ba2b4190b9073c8f4cac0cefc2a50`

Detailed [report.json](report.json) SHA-256: `cecdec1d591c4f714b4d5c33ee68e56fe16023f39250522ad5aadeb3869633a7`

| Model | Raw frames + layouts | Adaptive frames + layouts | Saved | Checkout median ratio | Storage gate |
| --- | ---: | ---: | ---: | ---: | --- |
| FreeCAD BIMExample | 9,123,222 + 2,002 | 9,123,222 + 2,002 | 0.00% | 1.22× | Miss |
| 3MF Consortium cube gears | 1,967,325 + 1,294 | 1,948,343 + 1,918 | 0.93% | 0.87× | Miss |
| PrusaSlicer seam test object | 10,608,989 + 1,413 | 8,223,555 + 2,448 | 22.47% | 1.24× | Pass |

Every model met the 2× checkout limit. Only PrusaSlicer met the 10% retained-byte threshold.

| Model / arm | Add ms | Commit ms | Checkout ms | fsck ms | Unique retained chunks | Reuse excluding identical no-op |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| FreeCAD BIMExample / raw | 124.54 | 85.22 | 57.53 | 44.57 | 11 | 0 chunks (0 logical bytes) |
| FreeCAD BIMExample / adaptive | 150.78 | 79.28 | 70.36 | 65.65 | 11 | 0 chunks (0 logical bytes) |
| 3MF Consortium cube gears / raw | 54.46 | 66.78 | 72.45 | 21.44 | 6 | 0 chunks (0 logical bytes) |
| 3MF Consortium cube gears / adaptive | 77.69 | 95.80 | 63.36 | 12.77 | 12 | 0 chunks (0 logical bytes) |
| PrusaSlicer seam test object / raw | 121.10 | 88.12 | 67.82 | 41.02 | 7 | 0 chunks (0 logical bytes) |
| PrusaSlicer seam test object / adaptive | 159.10 | 113.66 | 84.14 | 41.30 | 15 | 2 chunks (2,508,691 logical bytes) |

- **FreeCAD:** All five recorded upstream versions had identical raw and adaptive layouts.
- **Cube gears:** Only the controlled resave changed layout. It saved 18,358 bytes overall without reusing previously retained chunks on any changed observation.
- **PrusaSlicer:** The metadata edit and reorder changed layout. The reorder reused two chunks totaling 2,508,691 logical bytes and added 6,138 frame bytes plus 793 layout bytes, versus 2,383,042 plus 273 with ordinary raw CDC.

These are retained frame and layout file lengths, not filesystem allocation or overall repository size. The two 3MF histories use controlled package edits and resaves; only the BIM model uses upstream revision history. Timings are descriptive: one machine, no page-cache flush, and a 2,144.09 ms raw add outlier on PrusaSlicer. Per-observation CPU/wall timings, timing ranges, storage and reuse are in the JSON. The comparison does not qualify other codecs or filesystems, old clients, or a default change.
