# What survives a model revision?

Tanmay Sheoran · 16 December 2026 · [Technical paper](https://lackofabetter.work/technical-papers/geometry-aware-delta-compression/) · [Reproduction guide](../research/README.md)

The two cars differ by a pair of deflectors near the front wheels. After remeshing, only **2 of 5,922** chunks in the new coarse DrivAer mesh matched the original. Matching the vertices of each face told a different story: **97.85%** of the faces still had a counterpart.

TalosCI used those matches to reduce new storage from **4.276 GB to 1.345 GB**. After garbage collection, a clean checkout reproduced all seven original files. The test for success was exact: the names, lengths and every one of the 7,598,894,369 bytes had to match.

![Oblique projection of the first 4,194,304 points of the medium DrivAer target, a separate sample from the full coarse test.](../site/research/medium.webp)

The image shows the **medium** mesh sample. The complete seven-file benchmark used the **coarse** mesh. That distinction matters: the larger source has 136,129,167 points, but the sample covers only 3.08% of them.

## Nine targets, one storage scale

![Storage for nine targets, plotted as a fraction of the input size for Zstd-3, FastCDC and spatial deltas.](../site/research/comparison.svg)

Read across each row. Shorter bars mean fewer stored bytes. **Zstd-3** compresses each target file independently. **FastCDC** splits files at boundaries determined by their content and stores chunks the repository doesn’t already have. **Spatial delta** predicts coordinates or connectivity from an earlier mesh and records the exact corrections. A dash means the method was not tested.

| Input | Original | Zstd-3 | FastCDC | Spatial delta |
| --- | ---: | ---: | ---: | ---: |
| DrivAer coarse, seven files | 7,598.89 MB | 4,289.67 MB | 4,275.76 MB | **1,344.65 MB** |
| DrivAer medium, first 3.08% of points | 100.66 MB | 94.17 MB | 94.14 MB | **56.81 MB** |
| NASA channel, repacked points | 5.85 MB | 810.61 kB | 1.04 MB | **481.66 kB** |
| NASA channel, complete UGRID | 13.79 MB | **3.62 MB** | 3.70 MB | — |
| Windsor sample, 100% reordered | 3.15 MB | 1.46 MB | 1.48 MB | **348.61 kB** |
| Formula 1000 SolidWorks | 663.41 MB | 569.49 MB | **329.09 MB** | — |
| Formula 1000 STEP | 203.67 MB | 58.32 MB | **51.57 MB** | — |
| PERRINN 424 Blender and FBX | 40.72 MB | **17.53 MB** | 17.81 MB | — |
| PERRINN 424 surface STL | 860.25 MB | **383.21 MB** | 387.23 MB | — |

Units are decimal. The two right columns assume an available base except for the single STL snapshot. FastCDC counts new framed chunks, plus the target layout on Windsor only. The coarse DrivAer spatial result counts new repository frames; the other spatial results count complete point patches. The comparison excludes filesystem allocation and general repository metadata. [Coarse results](../research/results/drivaer.json) · [Full-file sizes](../research/results/full.json) · [Point and UGRID results](../research/results/scale.json) · [Vehicle results](../research/results/vehicles.json)

## How long does a revision take?

![Measured write and restore rates by target and workflow. Each row names the operation used.](../site/research/workflows.svg)

The bars show uncompressed target MB per second. Read the two bars within a row together. The repository rows time `add` and a clean checkout. Point rows time a standalone patch encoder and decoder. The chunk-store rows time raw encoding and decoding without repository bookkeeping. Different inputs, hardware use and file counts make these **workflow observations**, not a ranking of formats.

The complete DrivAer checkout was 2.44 times as fast as adding the revision. Formula 1000 went the other way: adding the 441 SolidWorks files took a median **8.18 seconds**, while restoring them took **11.14 seconds**. Reusing a file’s chunks doesn’t remove the need to write the whole file back. All 21 new timed round trips reproduced the original bytes. Cache state was uncontrolled; the three STL restores ranged from 4.06 to 7.27 seconds.

¹ The coarse DrivAer repository run used eight threads and was measured once. ² Windsor used one worker and temporary memory-backed storage. The seven remaining targets used two Rayon threads and disk-backed scratch. Repeated results use the median of three trials. Independent verification runs outside the timed operations. [Workflow trials](../research/results/workflows.json) · [Windsor trials](../research/results/geometry.json)

## DrivAer: count the base before choosing a codec

![Coarse DrivAer projected from the side. Orange points without reciprocal matches cluster around the front wheel.](../site/research/drivaer.webp)

In OpenFOAM a point’s position in an array becomes its label. Renumbering a vertex can change every face that references it. In the [AutoCFD5 coarse pair](https://autocfd.org/case2/), only 412,063 of 203,487,274 matched faces kept the same label. The spatial encoder matched vertices first, then compared polygon cycles, accounting for rotation and reversed winding. It preserved target order and stored corrections for every prediction.

With 2a already in the repository, the delta saved **68.55%** of the new chunk bytes. If both revisions count against the storage budget, add the same 4.221 GB base to each result. The totals become **5.566 GB versus 8.497 GB**, a **34.50%** saving. The verified add took 980.77 seconds and checkout took 401.99 seconds. Those costs can outweigh storage savings for short-lived meshes. [Full benchmark](../corpus/README.md#native-vcs-benchmark)

## NASA: shuffling bytes gets close

| Coordinates through the bump | Selected grid lines near the wall |
| --- | --- |
| ![Section through the fine-grid coordinates.](../site/research/nasa-points.webp) | ![Oblique view of the fine channel grid.](../site/research/nasa-grid.webp) |

The [NASA 3D Bump-in-channel grids](https://tmbwg.github.io/turbmodels/bump3d_grids.html) describe the same wall at two resolutions, from 32,841 to 243,729 points. I reversed the byte order of each binary64 coordinate and wrapped the triples in OpenFOAM point-file framing. Reversing the conversion recovered the original coordinate bytes. No topology entered this test.

| Point representation, in bytes | DrivAer medium prefix | NASA fine grid |
| --- | ---: | ---: |
| FastCDC, new frames | 94,137,655 | 1,041,327 |
| Independent Zstd-3 | 94,168,723 | 810,605 |
| Same-label XOR, then shuffle and Zstd-3 | 77,899,767 | 806,977 |
| Independent byte shuffle and Zstd-3 | 73,754,885 | 497,307 |
| Spatial patch | **56,806,135** | **481,656** |

The NASA patch was **53.75% smaller than FastCDC**. But grouping corresponding bytes together before compression produced a snapshot only 15,651 bytes larger than the patch. The patch’s advantage over this independent control was **3.15%**, compared with **22.98%** on the DrivAer prefix. Counting a shared shuffled base reduces those advantages to 2.74% and 11.50%, respectively.

The complete NASA UGRID includes connectivity. On that original file, FastCDC found no shared chunks and used 2.31% more bytes than independent Zstd-3. A UGRID topology delta remains untested. [Scale recipe and byte boundaries](../research/benchmarks/scale.md)

## Windsor: the fastest writer made a much larger file

![The fully reordered Windsor point sample still outlines the same body and wheels.](../site/research/windsor.webp)

I sampled 131,072 [Windsor](https://autocfd.org/autocfd2/) points, moved 2,048 of them slightly, then changed the row order. With labels intact, bsdiff needed 2,829 bytes versus 7,125 for the spatial patch. At 10% reordering bsdiff still won. Once all rows moved, the spatial patch was 6.85% smaller than bsdiff. On unrelated coordinates the smallest result came from an independent shuffled snapshot.

![All twelve methods on fully reordered Windsor points, with stored kB, encode and decode MB per second, and peak MiB.](../site/research/throughput.svg)

For the fully reordered file, LZ4 encoded at **204.30 MB/s** versus **6.43 MB/s** for spatial prediction, but wrote more than six times as many bytes. The spatial decoder needed no search and read at **88.44 MB/s**. The full controls cover 68 combinations and 204 verified round trips. A separate eight-target series with progressively more movement consumed 11.34 MB with an anchored base versus 17.30 MB for independent snapshots. [General controls](../research/results/baselines.json) · [Spatial controls](../research/results/geometry.json) · [Fixed-anchor series](../research/results/series.json)

## Formula 1000: separate whole-file reuse from shared chunks

| SolidWorks rear suspension assembly | ChassisTop STEP export |
| --- | --- |
| ![Cropped assembly preview with the rear suspension attached to the frame.](../site/research/formula-sw.webp) | ![Shaded view of the tubular chassis rendered from STEP.](../site/research/formula-step.webp) |

[![Ludemann Engineering](../site/research/ludemann.webp)](https://www.ludemannengineering.com/)

Formula 1000 by [LudemannEngineering.com](https://www.ludemannengineering.com/). Cropped preview and STEP render under the [original Attribution-ShareAlike International Public License v1.0](https://github.com/LudemannEngineering/Formula-1000-Race-Car/blob/a5422d3245f94f233e1818a9e88a6414ee5547ee/LICENSE.txt).

The [SolidWorks cleanup](https://github.com/LudemannEngineering/Formula-1000-Race-Car/compare/bd2d219ef7f4fa05c90c184750477ef3648d17f4...a5422d3245f94f233e1818a9e88a6414ee5547ee) retained 214 files and changed 227. The same target cost 556.23 MB of chunks in a fresh store and 329.09 MB with the base present. Of the 227.14 MB saved, **187.18 MB** came from chunks referenced by unchanged files and **39.96 MB** came only from nonidentical target files.

| Raw chunk workflow | Base | Fresh target | Added to base | Reuse vs fresh |
| --- | ---: | ---: | ---: | ---: |
| Formula 1000 SolidWorks | 571.85 MB | 556.23 MB | 329.09 MB | **40.84%** |
| Formula 1000 STEP | 6.86 MB | 58.43 MB | 51.57 MB | **11.74%** |
| PERRINN 424 Unity | 19.19 MB | 18.27 MB | 17.81 MB | **2.53%** |

The STEP release kept two files and added 35. The two old files explain all its reuse. These measurements describe byte reuse, not changes in CAD features. [Vehicle inputs and per-file digests](../research/datasets/vehicles.json)

## PERRINN 424: two assets, two questions

| Unity Car V2 body, February 2024 | AirShaper STL, May 2023 |
| --- | --- |
| ![Side profile from the newer FBX body.](../site/research/perrinn-fbx.webp) | ![Oblique rendering of the complete published surface STL.](../site/research/perrinn-stl.webp) |

In [Nico Perrin’s Unity history](https://github.com/NicoPerrin424/project-424-unity/compare/01ba19cfbc7a97dc242b6afec2bed72dfd13b886...bdf262840ebf9c04bbd40b7c1ca748896f3f43d0), both body files changed and both collider files stayed identical. Those colliders accounted for all 462,231 bytes of reuse. The Blender version changed too, so this does not isolate the cost of a design edit.

The separate [AirShaper surface](https://app.airshaper.com/simulations/perrinn-424-06e288) contains 17,205,028 triangles. Its 656 chunks were all unique. Together they cost 1.05% more than one Zstd-3 frame. VCS ingest exceeded the 2 GiB test budget while computing STL metadata, so this single snapshot used the raw chunk store directly. It supplies no evidence about an STL delta or native CAD. The [PERRINN design](https://discover.perrinn.com/424/424-design) was viewable, but the tested anonymous Onshape export returned HTTP 401. [Vehicle methodology](../research/benchmarks/vehicles.md)

## What a repository should keep

For every revision, measure a standalone snapshot as well as a patch. Count the base if it would otherwise be discarded. Where chunking already captures unchanged files, ask how much of the remaining saving comes from inside the edited files. Where renumbering defeats chunking, compare spatial prediction with the simplest reversible transform that works without a base.

The coarse DrivAer pair is still the only complete volume-mesh delta in this study. Testing independently remeshed histories from other generators would establish how often the connectivity result holds. All experiments here use model inputs and verify reconstructed bytes, not solver results or engineering validity.
