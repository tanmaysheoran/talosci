---
title: CPU & CUDA
description: Which codec stages run on the CPU, which can use CUDA, and how workers, streams and configuration interact.
sidebar:
  order: 9
---

Talos can use several CPU threads even when GPU acceleration is off. With CUDA on, the CPU still coordinates work. A GPU is good at asking millions of similar questions at once. It cannot make reading, verifying and writing gigabytes of data free.

## What runs where?

| Operation | Parallel CPU | CUDA when available |
| --- | --- | --- |
| Raw chunks | Bounded reads, compression, checks and writes | CPU path |
| STL | Canonical geometry and presentation streams | CPU path |
| UGRID | Block processing, size comparison and trial decode | Byte shuffles, differences and inverse transforms |
| Points | Spatial indexes, residual packing, tie checks and compression | Forward and reverse searches, coordinate reconstruction |
| Faces | Bucket, sort and compare cycles. Handle non-quads on hybrid runs. | Index four-vertex faces, check exact matches and return orientation |
| Cells | Gather incidence, intersect candidates and filter reuse | CPU path |
| Replay | Unpack blocks, trial decode on add, order and verify writes | Rebuild face loops and cell references on checkout |

## Four workers and four streams mean different things

Rayon schedules Rust tasks across a pool of CPU workers. The T4 VM exposed two logical CPUs. We used four workers, so some tasks could wait for I/O while others ran. Four workers don’t create four physical cores. Raw and UGRID batches are capped at four, and some bookkeeping stays serial.

For GPU checkout, Talos uploads the base topology and inverse maps once. Four reusable CUDA streams accept independent blocks of up to 65,536 faces each. A prefix scan converts polygon lengths into write offsets. For example, lengths `4, 3, 4` give ends `4, 7, 11`. A segmented scan carries previous-cell predictions only until the next absolute predictor. Each block starts fresh.

The streams allow overlap. How much overlap actually occurs depends on the host and device. Results return in file order. If a device allocation or call fails, Rust can retry the stage on CPU. The committed bytes remain readable on a CPU-only computer.

## Turn it on

In Workbench, open **Project settings → Mesh processing → Use GPU when available**. The command flag takes priority over the project preference, which overrides the global preference. GPU use defaults to off. The UGRID and OpenFOAM codec switches are separate.

```bash
talos config --global compute.gpu true
talos config compute.gpu false
talos config --unset compute.gpu
talos gpu
talos gpu --build
RAYON_NUM_THREADS=4 talos add --gpu case/constant/polyMesh
talos checkout --no-gpu main
```

On Linux with an NVIDIA driver and CUDA Toolkit, Talos compiles four embedded CUDA sources to a cached shared library. The cache key includes the sources. Explicit GPU requests report dispatches and fallbacks. Execution happens on the machine doing the operation. Colab was a separate test machine.

<span class="source-note">crates/talos-core/src/cuda.rs · crates/talos-core/cuda/{ugrid,polymesh,quads,replay}.cu</span>
