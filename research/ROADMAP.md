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
