# What survives a model revision?

Tanmay Sheoran · 16 December 2026 · Version 4 · [Technical paper](https://lackofabetter.work/technical-papers/geometry-aware-delta-compression/) · [Reproduction guide](../research/README.md)

The two cars differ by a pair of deflectors near the front wheels. After remeshing, only **2 of 5,922** chunks in the new coarse DrivAer mesh matched the original. Matching the vertices of each face told a different story: **97.85%** of the faces still had a counterpart.

TalosCI’s **Geometry-aware delta** used those matches to reduce new storage from **4.276 GB to 1.345 GB**. After garbage collection, a clean checkout reproduced all seven original files. The test for success was exact: the names, lengths and every one of the 7,598,894,369 bytes had to match.

![Oblique projection of the first 4,194,304 points of the medium DrivAer target, a separate sample from the full coarse test.](../site/research/medium.webp)

The image shows the **medium** mesh sample. The complete seven-file benchmark used the **coarse** mesh. That distinction matters: the larger source has 136,129,167 points, but the sample covers only 3.08% of them.

## Nine targets, one storage scale

Read across each row. Shorter bars mean fewer stored bytes. **Zstd-3** compresses each target file independently. **FastCDC** splits files at content-dependent boundaries, reuses matching chunks and compresses new ones with Zstd-3 when that saves space. **Geometry-aware delta** uses an earlier mesh to predict coordinates and, for complete OpenFOAM meshes, connectivity. It records the exact corrections.

### Mesh and point comparisons

![Four verified comparisons of Zstd-3, FastCDC and Geometry-aware delta as a share of the original input.](../site/research/comparison.svg)

| Input | Original | Zstd-3 | FastCDC | Geometry-aware delta |
| --- | ---: | ---: | ---: | ---: |
| DrivAer coarse, seven files | 7,598.89 MB | 4,289.67 MB | 4,275.76 MB | **1,344.65 MB** |
| DrivAer medium, first 3.08% of points | 100.66 MB | 94.17 MB | 94.14 MB | **56.81 MB** |
| NASA channel, repacked points | 5.85 MB | 810.61 kB | 1.04 MB | **481.66 kB** |
| Windsor sample, 100% reordered | 3.15 MB | 1.46 MB | 1.48 MB | **348.61 kB** |

Only the coarse DrivAer result includes connectivity. The other three Geometry-aware delta results count complete patches for coordinates alone. The base is already available in all four tests.

### File storage comparisons

![Five verified comparisons of Zstd-3 and FastCDC on original files.](../site/research/file-storage.svg)

| Input | Original | Zstd-3 | FastCDC |
| --- | ---: | ---: | ---: |
| NASA channel, complete UGRID | 13.79 MB | **3.62 MB** | 3.70 MB |
| Formula 1000 SolidWorks | 663.41 MB | 569.49 MB | **329.09 MB** |
| Formula 1000 STEP | 203.67 MB | 58.32 MB | **51.57 MB** |
| PERRINN 424 Blender and FBX | 40.72 MB | **17.53 MB** | 17.81 MB |
| PERRINN 424 surface STL | 860.25 MB | **383.21 MB** | 387.23 MB |

Both tables use decimal units. FastCDC counts new framed chunks with the base available, except for the single STL snapshot. Windsor also counts the target layout. The comparison excludes filesystem allocation and other repository metadata. [Coarse results](../research/results/drivaer.json) · [Full-file sizes](../research/results/full.json) · [Point and UGRID results](../research/results/scale.json) · [Vehicle results](../research/results/vehicles.json)

## How long does a revision take?

![Measured write and restore rates by target and workflow. Each row names the operation used.](../site/research/workflows.svg)

The bars show uncompressed target MB per second. Read the two bars within a row together. The repository rows time `add` and a clean checkout. Point rows time a standalone patch encoder and decoder. The chunk-store rows time raw encoding and decoding without repository bookkeeping. Different inputs, hardware use and file counts make these **workflow observations**, not a ranking of formats.

The complete DrivAer checkout was 2.44 times as fast as adding the revision. Formula 1000 went the other way: adding the 441 SolidWorks files took a median **8.18 seconds**, while restoring them took **11.14 seconds**. Reusing a file’s chunks doesn’t remove the need to write the whole file back. All 21 new timed round trips reproduced the original bytes. Cache state was uncontrolled; the three STL restores ranged from 4.06 to 7.27 seconds.

¹ The coarse DrivAer repository run used eight threads and was measured once. ² Windsor used one worker and temporary memory-backed storage. The seven remaining targets used two Rayon threads and disk-backed scratch. Repeated results use the median of three trials. Independent verification runs outside the timed operations. [Workflow trials](../research/results/workflows.json) · [Windsor trials](../research/results/geometry.json)

## DrivAer: count the base before choosing a codec

![Coarse DrivAer projected from the side. Orange points without reciprocal matches cluster around the front wheel.](../site/research/drivaer.webp)

In OpenFOAM a point’s position in an array becomes its label. Renumbering a vertex can change every face that references it. In the [AutoCFD5 coarse pair](https://autocfd.org/case2/), only 412,063 of 203,487,274 matched faces kept the same label. The encoder matched vertices first, then compared polygon cycles, accounting for rotation and reversed winding. It preserved target order and stored corrections for every prediction.

With 2a already in the repository, the delta saved **68.55%** of the new chunk bytes. If both revisions count against the storage budget, add the same 4.221 GB base to each result. The totals become **5.566 GB versus 8.497 GB**, a **34.50%** saving. The verified add took 980.77 seconds and checkout took 401.99 seconds. Those costs can outweigh storage savings for short-lived meshes. [Full benchmark](../corpus/README.md#native-vcs-benchmark)

## NASA: shuffling bytes gets close

| Coordinates through the bump | Selected grid lines near the wall |
| --- | --- |
| ![Section through the fine-grid coordinates.](../site/research/nasa-points.webp) | ![Oblique view of the fine channel grid.](../site/research/nasa-grid.webp) |

The [NASA 3D Bump-in-channel grids](https://tmbwg.github.io/turbmodels/bump3d_grids.html) describe the same wall at two resolutions, from 32,841 to 243,729 points. I reversed the byte order of each binary64 coordinate and wrapped the triples in OpenFOAM point-file framing. Reversing the conversion recovered the original coordinate bytes. No topology entered this test.

| Point representation, in bytes | DrivAer medium prefix | NASA fine grid |
| --- | ---: | ---: |
| FastCDC | 94,137,655 | 1,041,327 |
| Zstd-3 | 94,168,723 | 810,605 |
| Index XOR | 77,899,767 | 806,977 |
| Shuffle + Zstd-3 | 73,754,885 | 497,307 |
| Geometry-aware delta | **56,806,135** | **481,656** |

Index XOR first compares each coordinate to the same row of the base, then shuffles the differences and compresses them with Zstd-3. Shuffle + Zstd-3 groups corresponding bytes without using a base. On NASA, Geometry-aware delta was **53.75% smaller than FastCDC**, but saved only 15,651 bytes (**3.15%**) over Shuffle + Zstd-3. On the DrivAer prefix the saving over Shuffle + Zstd-3 was **22.98%**. Counting a shared shuffled base reduces those advantages to 2.74% and 11.50%, respectively.

The complete NASA UGRID includes connectivity. On that original file, FastCDC found no shared chunks and used 2.31% more bytes than Zstd-3. [Scale recipe and byte boundaries](../research/benchmarks/scale.md)

## Windsor: the fastest writer made a much larger file

![The fully reordered Windsor point sample still outlines the same body and wheels.](../site/research/windsor.webp)

I sampled 131,072 [Windsor](https://autocfd.org/autocfd2/) points, moved 2,048 of them slightly, then changed the row order. With labels intact, bsdiff needed 2,829 bytes versus 7,125 for Geometry-aware delta. At 10% reordering bsdiff still won. Once all rows moved, Geometry-aware delta was 6.85% smaller than bsdiff. On unrelated coordinates Shuffle + Zstd-3 won.

![All twelve methods on fully reordered Windsor points, with stored kB, encode and decode MB per second, and peak MiB.](../site/research/throughput.svg)

For the fully reordered file, LZ4-1 encoded at **204.30 MB/s** versus **6.43 MB/s** for Geometry-aware delta, but wrote more than six times as many bytes. The delta decoder needed no search and read at **88.44 MB/s**. The full controls cover 68 combinations and 204 verified round trips. A separate eight-target series with progressively more movement consumed 11.34 MB with an anchored base versus 17.30 MB for independent snapshots. [General controls](../research/results/baselines.json) · [Point controls](../research/results/geometry.json) · [Fixed-anchor series](../research/results/series.json)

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

The separate [AirShaper surface](https://app.airshaper.com/simulations/perrinn-424-06e288) contains 17,205,028 triangles. Its 656 FastCDC chunks were all unique. Together they cost 1.05% more than one Zstd-3 frame. This single snapshot used the raw chunk store directly. [Vehicle methodology](../research/benchmarks/vehicles.md)

## What a repository should keep

For every revision, measure a standalone snapshot as well as a patch. Count the base if it would otherwise be discarded. Where chunking already captures unchanged files, ask how much of the remaining saving comes from inside the edited files. Where renumbering defeats chunking, compare Geometry-aware delta with the simplest reversible transform that works without a base.

The coarse DrivAer pair is the only complete volume mesh tested with Geometry-aware delta. All experiments use model inputs and verify reconstructed bytes, not solver results or engineering validity.

## Future work

- **Larger OpenFOAM meshes:** process the complete medium DrivAer pair, including connectivity. Compare with bsdiff and xdelta3 at full scale and repeat on mesh histories from other generators.
- **UGRID and other volume formats:** test Geometry-aware delta on original NASA UGRID coordinates and connectivity together, then on VTK and Fluent revision pairs.
- **SolidWorks and STEP:** track parts, assemblies and surfaces across saves made in the same tool version. Use two revisions of the same STEP assembly rather than an expanding release.
- **Blender and FBX:** match objects and meshes across edits while keeping the exporter version fixed. Obtain authorized native [PERRINN CAD](https://discover.perrinn.com/424/424-design) exports for a separate test.
- **STL:** obtain a second PERRINN surface revision and reduce VCS metadata memory use below the 2 GiB trial limit. Compare Geometry-aware delta with FastCDC and the separate `mesh-cells-v1` cell deduplication codec.

Require byte-exact restoration and record the base cost, patch size, peak memory and write and restore times before adding a result.
