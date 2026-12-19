# TalosCI research roadmap after v5

17 December 2026 · [Paper](https://lackofabetter.work/technical-papers/lossless-ugrid/) · [Measurements](results/model-check.json) · [Ordering experiment](results/ugrid.json)

The next engineering question is whether an 8 GiB workstation can restore a
multi-gigabyte model quickly while leaving enough memory for its other work.
These are proposed experiments and acceptance criteria, not measured speedups.

## What every change must preserve

1. Compare the restored path set, lengths and **every byte through EOF** with
   the input. Record content hashes independently. Include signed zero, NaN
   payloads where supported, byte order, padding, tags and uncommon framing.
   A preview, a small geometric error or matching solver output cannot pass this test.
2. Verify the inverse before choosing a new representation. Use raw storage
   for an unsupported or unprofitable input. Reject corrupt stored data before
   replacing any destination. Test truncation, bit flips, wrong bases, interrupted
   writes, full scratch disks and cancellation.
3. Test checkout after GC, eager and lazy clone, hydration and repeated restore
   to different paths. Run with one and multiple workers. For the same format,
   compressor build and settings, require identical ordered layout and frame hashes.
   Keep a CPU decoder for every persisted format.
4. Report compressed frames, layouts, required bases and scratch **separately**.
   A new format needs a version, compatibility fixtures and an older-reader policy.

## 1. Establish repeatable CPU and I/O baselines

**Start here:** `polymesh_vcs_bench`, `workflows.py`, `formats.py`, `ugrid.py`.
Use the same release build, pinned inputs and a fresh store for every trial.
Record CPU, memory limit, filesystem, compiler, Zstd version and power state.
Alternate one, two, four and eight workers. Separate warm and cold cache
protocols and keep other disk-heavy jobs out of timing runs.

Add machine-readable stage timings for matching, sort, compression, trial
decode, cost comparison, sync and publication. Record bytes read and written,
peak RSS, anonymous vs file-backed pages, swap, major faults and scratch peak.
Publish individual trials and medians; report tail latency only with enough repeats.
Include the seven-file DrivAer pair, the 441-file SolidWorks revision and a
low-reuse control. Investigate regressions individually: v5's faster DrivAer
checkout did not imply faster restores on every input.

## 2. Reduce memory and scratch before increasing concurrency

The isolated coarse run used **6.70 GiB peak RSS** and **21.18 GiB sampled
additional disk**. First measure which stages set those peaks.

- Compare compact face fingerprints plus a final full-cycle check against the
  existing full-polygon buckets. Repartition skewed buckets. Never use a
  fingerprint alone to decide a match.
- Test a shared byte budget for map blocks, compression buffers and ordered
  read-ahead. Throttle concurrent work on memory pressure; reserve space for
  the OS and prefer disk-backed scratch to a shared RAM filesystem.
- Pipeline independent topology blocks with ordered publication. For office
  CAD workloads, test small groups of files with one metadata writer. Preserve
  locks, hydration, durability and per-file failure semantics.
- Measure an optional cached raw base against its storage and invalidation
  costs. Test histories longer than two revisions.

**Provisional targets** on the reference machine: at most 4 GiB peak RSS and
12 GiB additional scratch, no swap growth, and no increase in framed bytes on
the fixed coarse pair. Report misses rather than weakening verification.

## 3. GPU feasibility and go/no-go decision

### DrivAer topology experiments

The [first integrated T4 run](results/polymesh-topology-t4.json) reduced
add time by 26.3% and checkout by 14.4% on one coarse revision pair. The
implementation uses an exact on-device hash table rather than the proposed
sort below, four replay streams, and predictor IDs plus tie flags. Returning
fewer bytes did not win the standalone point encode comparison. All seven
layouts matched the [earlier point-only run](results/polymesh-t4.json).

Next, alternate backend order on repeated trials, measure device memory and
test a second mesh family. Investigate the 87.68 s spent rebuilding streams on
checkout and 117.83 s in independent CPU topology verification on add. Keep
the verification gate. The original proposals from the
[local full-mesh profile](results/polymesh-profile.json) follow for comparison.

1. **Match quadrilaterals without scratch buckets.** The compact face offsets
   show 198,800,122 of 204,385,222 base faces and 202,292,603 of 207,956,264
   target faces are quads (97.3% on each side). Stream validated records to
   the GPU and canonicalize four labels per face. A packed base index of four
   `u32` labels plus one face ID costs 3.70 GiB before sort workspace. Keep the
   sorted base on-device and stream target batches. Compare whole cycles, mark
   duplicate base keys, and count target claims **across all batches** before
   publishing unique matches. Retain the CPU matcher for other arities and
   insufficient VRAM. Reuse rotation and winding from the match for payload
   prediction if profiling justifies buffering those codes. A GPU sort alone
   leaves the bulk of partition I/O intact.
2. **Replay against a device-resident base.** The base faces, owner and
   neighbour files total 5.34 GiB. Budget separately for inverse vertex/cell
   maps, staging and temporary scans. Start with large devices and keep a
   bounded CPU fallback. Stream the target face map, codes, literals and
   incidence residuals by existing 65,536-face blocks. Compute polygon offsets
   by prefix scan, replay rotations and winding, and use segmented scans for
   previous-owner/neighbour predictors. Reset at each block, validate bounds,
   emit in original order and keep CPU checksum and atomic publication. Count
   the cost of returning 5.44 GiB of target topology to the host.
3. **Trim point transfers.** Test returning just the predictor IDs and tie
   flags from the forward search. The host already recomputes both residuals
   in `device_planes`; writing them there instead of reading both GPU planes
   would reduce the forward result from 53 to 5 bytes per point (3.52 GB less
   on 2b). Compare both paths with the same compression and pairing checks.
   This optimizes a smaller part of the full workflow than topology.

Gate each pilot on the published pairing digest, identical patch and layout
hashes, collision and duplicate tests, and all seven restored files. Alternate
CPU and GPU runs on one machine and include transfers and synchronization.
Measure the separate cost of rebuilding base streams: GPU kernels alone cannot
eliminate it.

### Original v5 plan

The v5 host has Intel UHD 620 graphics. In the test session OpenCL enumerated
zero platforms and Vulkan exposed only `llvmpipe`, a CPU implementation. No
GPU acceleration was measured. The Workbench renderer and storage codec are
separate workloads.

1. **Capability probe.** On a host with a hardware compute queue, record the
   physical device, driver, backend, storage-buffer limits, available memory
   and supported numeric precision. Distinguish software Vulkan from hardware.
   Keep CPU-only builds installable and make device selection opt-in.
2. **Integer pilot.** Prototype byte-plane transposition and modular label
   differences on UGRID blocks, then prefix sums for the inverse. Use bounded
   double buffers. Compare host and device blocks *before compression*. Keep
   compression, final hashing and atomic publication on CPU initially.
3. **Matching pilot.** Only if profiling supports it, batch spatial candidate
   generation and face-key grouping. Recheck distances, tie breaks, reciprocal
   uniqueness and complete polygon cycles on CPU. Use the exact CPU search
   whenever the candidate set cannot prove the same result. Do not round
   binary64 coordinates to fit a device.
4. **Whole-job comparison.** Test an integrated GPU and a discrete GPU against
   the best CPU configuration on the same host. Include device initialization,
   transfers, queue waits, synchronization, validation and file writes. Measure
   shared memory contention, energy per GiB and break-even input size.

**Gate:** require zero mismatches, successful recovery on device loss and a
repeatable end-to-end improvement (initial target: 20% lower median time on
two large workloads). If the device loses on a small input, route that size to
CPU. If no workload passes, publish the negative result and keep the CPU path.

## 4. Test whether ordering gains generalize

- Start with multiple shuffle seeds, block sizes and mesh numbering schemes.
  Separate byte shuffling, integer differencing, chunk reuse and Zstd in a
  controlled ablation. Count permutation metadata if an encoder changes order.
- Add independent mixed-element and unstructured UGRID producers, both
  endiannesses and both coordinate widths. Compare full snapshots to a
  base-dependent predictor with costed maps. Test VTK XML and Fluent next.
- Acquire complete medium DrivAer inputs and connectivity before making any
  full-medium claim. Compare with independent Zstd, FastCDC and binary patch tools.
- Use paired SolidWorks saves, same-assembly STEP exports, fixed-version
  Blender/FBX exports and two revisions of the same STL. Separate whole-file reuse
  from reuse inside edited files. Add bounded, exact STL metadata processing.

For each milestone publish the input manifest, command, build identity, raw
observations, verified restore counts, rejected cases and interpretation.
Distribute only data permitted by the source licences.
