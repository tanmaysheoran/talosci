# Adaptive archive history qualification

Compare the same file histories in fresh, offline Talos repositories. One arm sets `codec.adaptive=false` and must store `raw-cdc` layouts. The other sets `codec.adaptive=true` and may also store [`adaptive-streams-v1`](../../../docs/spec/adaptive-streams-v1.md). Both use ordinary add and commit. An unchanged layout is a valid outcome.

There are two studies:

- [Results by file family](#results-by-file-family) measures the current planner on STEP, SolidWorks, STAR-CCM+, VTK, FBX, Blender, Fluent and PDF files.
- The [archive study](#inputs) covers five-step FreeCAD and 3MF histories. Its recorded results predate `adaptive-streams-v1` and show chosen cut points only.

## Results by file family

<!-- families:start -->
| Family | Model | Revisions | Saved | First save | Add, ordinary → adaptive | Restore, ordinary → adaptive | Restore ratio |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| ZIP archives | freecad-bim | 5, recorded | 37.6% | −6.0% | 97 → 800 ms | 54 → 258 ms | 4.76× |
| ZIP archives | 3mf-cube-gears | 5, package edits | 76.0% | −12.1% | 42 → 138 ms | 62 → 81 ms | 1.30× |
| ZIP archives | 3mf-prusa-seam | 5, package edits | 53.5% | +0.1% | 94 → 351 ms | 76 → 72 ms | 0.96× |
| STEP | as1-tu-203 | 5, controlled edits | 60.2% | −58.2% | 44 → 78 ms | 43 → 64 ms | 1.50× |
| STEP | w12 | 5, controlled edits | 59.1% | −30.5% | 320 → 937 ms | 708 → 779 ms | 1.10× |
| STEP | formula-frame | 5, controlled edits | 48.0% | −10.6% | 121 → 295 ms | 123 → 139 ms | 1.13× |
| STEP | formula-chassis-top | 5, controlled edits | 43.2% | −13.3% | 197 → 580 ms | 332 → 295 ms | 0.89× |
| STEP | formula-driver | 5, controlled edits | 46.7% | −1.5% | 90 → 136 ms | 68 → 86 ms | 1.26× |
| STEP | formula-spring-damper | 5, controlled edits | 31.1% | −18.3% | 71 → 125 ms | 74 → 64 ms | 0.88× |
| STEP | formula-front-wing | 5, controlled edits | 28.1% | −21.3% | 71 → 110 ms | 54 → 79 ms | 1.45× |
| SolidWorks | solidworks-pedal-bushing | 2, recorded | 21.8% | +0.8% | 55 → 98 ms | 60 → 55 ms | 0.91× |
| SolidWorks | solidworks-lower-clevis | 2, recorded | 6.6% | −8.7% | 86 → 119 ms | 85 → 72 ms | 0.85× |
| SolidWorks | solidworks-upright-lug | 2, recorded | 34.7% | −3.6% | 92 → 180 ms | 86 → 91 ms | 1.05× |
| SolidWorks | solidworks-rod-end-ball | 2, recorded | 48.9% | −0.4% | 73 → 200 ms | 54 → 78 ms | 1.44× |
| SolidWorks | solidworks-four-wheels | 2, recorded | 15.7% | −14.2% | 372 → 3,271 ms | 340 → 1,976 ms | 5.81× |
| STAR-CCM+ | starccm-grid | 3, recorded | 58.0% | −59.3% | 248 → 530 ms | 354 → 512 ms | 1.45× |
| STAR-CCM+ | starccm-depth | 4, recorded | 34.1% | −19.3% | 287 → 664 ms | 326 → 352 ms | 1.08× |
| VTK | ahmedml-boundary | 2, recorded | 36.0% | −35.9% | 887 → 3,813 ms | 1,339 → 1,758 ms | 1.31× |
| VTK | vtk-can | 1, one file | 26.7% | −26.7% | 129 → 143 ms | 69 → 80 ms | 1.15× |
| VTK | vtk-office | 1, one file | 18.3% | −18.3% | 54 → 86 ms | 64 → 72 ms | 1.12× |
| VTK | vtk-notch-disp | 1, one file | 0% | 0% | 87 → 120 ms | 72 → 81 ms | 1.13× |
| FBX | perrinn-fbx | 2, recorded | 49.6% | −20.9% | 194 → 1,046 ms | 132 → 232 ms | 1.76× |
| Blender | perrinn-blend | 2, recorded | 56.9% | −38.2% | 278 → 1,034 ms | 385 → 463 ms | 1.20× |
| Fluent HDF5 | fluent-mixing-elbow | 1, one file | 9.3% | −9.3% | 76 → 318 ms | 80 → 133 ms | 1.66× |
| Fluent HDF5 | fluent-mesh-3ddp | 1, one file | 14.1% | −14.1% | 90 → 614 ms | 95 → 192 ms | 2.03× |
| Fluent HDF5 | fluent-static-mixer | 1, one file | 15.4% | −15.4% | 68 → 392 ms | 88 → 158 ms | 1.80× |
| Fluent legacy | fluent-legacy-binary | 1, one file | 9.4% | −9.4% | 100 → 366 ms | 94 → 107 ms | 1.14× |
| Fluent legacy | fluent-legacy-text | 1, one file | 13.4% | −13.4% | 171 → 541 ms | 137 → 134 ms | 0.97× |
| PDF | autocfd5-meshes | 1, one file | 0% | 0% | 184 → 4,392 ms | 110 → 115 ms | 1.05× |
<!-- families:end -->

Talos measured every history with ordinary storage and with `codec.adaptive true`, three times each in alternating order, on a four-core i5-8250U laptop with a SATA SSD and two worker threads. Times are medians over all revisions. Other programs were running, so treat small differences in time as noise.

- **STEP qualified** and is on by default. Seven models from three sources kept 28–60% less data, every first save was smaller, and the slowest restore took 1.50 times as long. Six of them were [repeated on Google Colab](results/families-colab-step.json), all but the project's own W12 model. They stored the same bytes, and the slowest restore took 1.26 times as long.
- **FBX and Blender** kept 50% and 57% less data and restored within twice the ordinary time. Each has only two revisions here, so they stay optional. FBX also took 2.3 times as long to restore in the Colab comparison below. An FBX array stays compressed unless unpacking it saves at least 30%. That gives up about 6 points of saving to restore faster.
- **Archives vary.** A compressed member has to be recreated on one core. FreeCAD took 4.8 times as long to restore and the large SolidWorks assembly 5.8 times. The Prusa median hides a slower case: the last save unpacks an 18 MB model and took about six times as long in a separate test, while the other saves need no unpacking.
- **Adding a file is slower**, usually by up to 9 times. Talos tries several chunk sizes and arrangements, then restores the result once as a check.
- **Some files gain nothing**, such as the PDF and `vtk-notch-disp`. Talos still spends the time looking. The PDF took 24 times as long to add.

[`results/families.json`](results/families.json) holds the exact byte counts, timings, build digest and script digests. [`families.json`](families.json) pins every input by size and SHA-256 and says where it came from. No source files are published.

- **Recorded** histories are successive files from the source. **Controlled** STEP histories apply the edits in [`step_edits.py`](step_edits.py) to one file: an unchanged save, one moved point, a different entity order, then an inserted entity that renumbers the rest. **Package edits** come from the archive study below.
- **Saved** compares all chunk frames and layouts kept for the whole history. **First save** compares the first revision alone.

[Read the study](https://talosci.com/research/adaptive-streams/) or the [full paper](https://lackofabetter.work/technical-papers/adaptive-streams/).

To repeat the study, place the pinned files in one directory under the names in the manifest:

```sh
/path/to/rebuilt/python -B -m research.benchmarks.adaptive_history.families \
  --inputs "$INPUTS" --scratch "$SCRATCH" --label families --family step
```

Repeat `--family` to add families, or leave it out to run them all. A full run needs about 5 GB of scratch space.

## Restore without Talos

[`reader.py`](reader.py) follows the [format specification](../../../docs/spec/adaptive-streams-v1.md) and shares no code with the storage engine. It uses Python's own zlib and the `zstd` command. [`contents.py`](contents.py) stores every pinned save with Talos, rebuilds each one with this reader and checks its SHA-256. It also counts how many bytes each kind of segment restored.

```sh
/path/to/rebuilt/python -B -m research.benchmarks.adaptive_history.contents \
  --inputs "$INPUTS" --scratch "$SCRATCH" > contents.json
```

The [recorded run](results/contents.json) rebuilt all 82 saves.

## Compare two builds

[`builds.py`](builds.py) alternates two Talos builds on the same histories, each run in its own process and fresh repositories. Each folder must hold a `talos_ci` package with its native extension. The older build syncs every chunk on its own, so a busy disk would slow it down most. The script therefore checks the sync delay and the load average before, between and after each pair of runs. If either exceeds its limit, it runs the pair again and counts it under `discarded_pairs`.

```sh
/path/to/python -B -m research.benchmarks.adaptive_history.builds \
  --before "$BEFORE" --after "$AFTER" --inputs "$INPUTS" --scratch "$SCRATCH" \
  --family fbx --family blender > builds.json
```

The [recorded comparison](results/builds.json) covers commits `16a10af` and `a13857f`, before and after the work on save and restore speed. It ran on a Google Colab CPU machine with two virtual Xeon processors at 2.2 GHz and Ubuntu 24.04. The [same comparison on the laptop](results/builds-laptop.json) used the same two builds and stored the same bytes.

## Inputs

The [measured histories](results/summary.md) and [per-revision report](results/report.json) cover three pairs per model. Only the PrusaSlicer sequence cleared 10% retained storage savings. The default stays unchanged.

Acquire the seven originals yourself. For each entry in [`sources.json`](sources.json), save the bytes at `revisions[].raw` into an originals directory using the exact `revisions[].file` name. The runner has no downloader and does not write to that directory. The checked-in manifest contains metadata only.

| Model | History used | Upstream license evidence |
| --- | --- | --- |
| [FreeCAD BIMExample](https://github.com/FreeCAD/FreeCAD/commits/main/data/examples/BIMExample.FCStd) | Five consecutive distinct upstream versions of the same path, oldest to newest | Model terms unknown; see the upstream [model license correction](https://github.com/FreeCAD/FreeCAD/commit/c79a5665ec5439021db110f812d8f3d0789d2e23) and the [repository's LGPL-2.1 license](https://github.com/FreeCAD/FreeCAD/blob/20b531c4211f0f0b27f86f35ce6e4b00c322706d/LICENSE) |
| [3MF Consortium production cube gears](https://github.com/3MFConsortium/3mf-samples/commits/master/examples/production/cube_gears_prod.3mf) | Controlled history; only two upstream path entries were observed | [BSD-2-Clause](https://github.com/3MFConsortium/3mf-samples/blob/665e20dc4d7777fd4c9702bca86a2d4028440337/LICENSE) as published for the samples repository |
| [PrusaSlicer seam test object](https://github.com/prusa3d/PrusaSlicer/commits/master/tests/data/seam_test_object.3mf) | Controlled history; only one upstream path entry was observed | Model terms unknown; [repository license is AGPL-3.0](https://github.com/prusa3d/PrusaSlicer/blob/e60b8b119373cd1c0a97bb1c3812dbd0401b00e2/LICENSE) |

The pinned originals total 13,475,234 bytes. Pins include each upstream commit, path history, raw and blob URLs, SHA-256, full locally computed Git blob ID, and the abbreviated blob ID displayed on the upstream blob page when the pins were recorded. The runner checks the local bytes against both digest schemes. The abbreviated upstream ID is an independent cross-check, not a signed release digest.

Each controlled history uses these observations:

1. **Public original.** Save the pinned upstream archive.
2. **Byte-identical no-op.** Call add again on exactly the same bytes. The original snapshot must remain the tip, with nothing staged and zero additional frame and layout cost.
3. **Localized metadata edit.** Insert a legal XML comment in `[Content_Types].xml`. The parsed XML and all other members' compressed local records must stay identical.
4. **Reorder.** Reverse local record and central-directory order and fix directory offsets. All local record bytes, including compressed payloads and descriptors, must stay identical.
5. **Archive resave.** Repack every regular member using DEFLATE level 1, preserving member order and uncompressed contents.

The controls are valid package changes and do not simulate geometry edits or a vendor application resave. Archive members are read and CRC-checked in memory under compressed and expanded byte bounds. Nothing runs or extracts the members onto disk. The result records the zlib runtime and each generated archive digest; a different zlib version can produce a different resave.

## Run

From the root of the checkout, use Python 3.11 or newer with the rebuilt Talos package and native extension installed. Supply an existing scratch directory outside the checkout. The originals directory may be a separate directory under that scratch root.

```sh
/path/to/rebuilt/python -B -m research.benchmarks.adaptive_history.benchmark \
  --originals "$ORIGINALS" --scratch "$SCRATCH" --label reviewed-build --pairs 3
```

The runner prints a report path under a fresh directory in scratch. Temporary repositories, generated archives and private config are cleaned up; `report.json` remains. Use a non-sensitive build label. The report records source, script and native-extension digests, the native version and filename, and the corpus and measurements. It does not record local paths or usernames.

- **Correctness:** Every observation is restored into a missing workspace file and independently read through the historical API. Both byte strings must match the input; SHA-256 is checked too. Both arms must preserve artifact and content IDs, and native `fsck` must report no errors or deferred records.
- **Storage:** Counts actual loose chunk frames and serialized layout objects retained across the history, each once. It excludes other metadata, filesystem allocation and worktree bytes. Per observation the report records new frame and layout bytes, reused chunk counts and byte sizes, and whether the stored layout differs between arms. An equal layout does not explain why the planner kept it.
- **Timing:** Arms alternate and each pair uses fresh stores and two Talos worker threads. CPU and wall time are recorded for add, commit, forced checkout and `fsck`; copying inputs and checking restored bytes are outside those windows. Checkout medians exclude the repeated no-op checkout. Page caches are not explicitly flushed. Small timing differences are diagnostic.
- **Gate:** Exit `0` means all models have at least 10% lower retained frame-plus-layout bytes and an adaptive checkout median at most 2× raw. Exit `2` means a complete comparison missed at least one threshold. A data, integrity or runtime error exits unsuccessfully and leaves an incomplete report. This gate does not qualify earlier Talos releases, other filesystems, unrelated codecs, or a change to the default mode.

## Offline test

Using the rebuilt Talos Python, run the synthetic test without any downloads or originals:

```sh
/path/to/rebuilt/python -B -m unittest research.benchmarks.adaptive_history.test_gate
```

It tests the ZIP transformations and input pin check, then runs both native arms in temporary repositories and verifies the no-op, retained bytes, restored history and integrity checks. Timing thresholds and savings are measured without assuming either for the synthetic fixture.

## Does keeping the intermediate edit matter?

Use the two pinned 3MF originals and the same environment as above. The [reorder control](reorder.py) accepts an existing scratch directory outside the checkout and originals directory. It writes JSON to standard output. Run with Python assertions enabled.

```sh
/path/to/rebuilt/python -B -m research.benchmarks.adaptive_history.reorder \
  --originals "$ORIGINALS" --scratch "$SCRATCH"
```

The [recorded control](results/reorder.json) uses the release bindings built from `7ecc4a8` with two Rayon threads. Each model runs three histories under both policies, three alternating pairs apiece. `reverse-only` reverses the pinned original directly. `combined` writes the original and then observation four of the longer benchmark. `separate` inserts observation three before that same target. Each history starts in an empty repository. The runner checks restored bytes, artifact identity, native integrity and repeatable storage measurements. The JSON retains one copy of each set of matching rows. It omits timings.

| Model and policy | Combined, retained bytes | Separate, retained bytes | Cost of extra version |
| --- | ---: | ---: | ---: |
| PrusaSlicer, ordinary | 4,748,314 | 7,123,712 | 2,375,398 |
| PrusaSlicer, adaptive | 4,732,406 | 4,739,313 | 6,907 |
| Cube gears, either | 931,981 | 1,394,245 | 462,264 |

The cost of the extra version is the difference of the two history totals. The final write on the longer adaptive PrusaSlicer history added 6,931 bytes. The comparable target in the shorter history added 2,367,407. The two targets have identical content, artifact and layout IDs within each policy. Reversing the unedited PrusaSlicer original alone reused zero chunks and saved 15,914 bytes. The control passed 84 forced checkouts with matching historical reads and 36 clean integrity checks. It does not count toward the five-observation gate.

[Read the interactive study](https://talosci.com/research/adaptive-chunking/) or the [full paper](https://lackofabetter.work/technical-papers/adaptive-chunking/).
