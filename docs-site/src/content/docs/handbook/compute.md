---
title: CPU, CUDA and Vulkan
description: Select the GPU backend for a repository, build optional plugins, and check what ran for STL, UGRID and OpenFOAM.
sidebar:
  order: 9
---

Talos runs on CPU by default. To try a GPU, choose a backend and enable GPU use independently. These settings apply to storage work on the machine running Talos. Solver settings and committed formats stay the same.

## Choose a backend

In **Project settings → Mesh processing**, choose **Use GPU when available** and a **GPU backend**, then save. A project administrator can also select **Machine default** for either field. On a hosted project, the relevant machine is the server.

```bash
talos config --global compute.backend cuda
talos config --global compute.gpu true
talos config compute.backend vulkan
talos gpu
```

The example selects Vulkan in this repository and CUDA elsewhere. An unset backend defaults to `cuda`. A project value takes priority over the user’s global value for that key. `--gpu` and `--no-gpu` override permission for one `add`, `checkout`, `hydrate` or `mesh verify` command. The backend choice stays in effect.

```bash
talos add --gpu wing.stl
talos checkout --no-gpu main
talos config compute.gpu false
talos config --unset compute.gpu
talos config --unset compute.backend
```

## What runs where?

| Stage | CUDA | Vulkan |
| --- | --- | --- |
| Binary STL add | Optional ranker | Optional ranker |
| Binary STL restore | CPU | CPU |
| Binary UGRID add and restore | Embedded CUDA sources | Optional Vulkan plugin |
| OpenFOAM point searches and coordinate reconstruction | CUDA | CPU |
| OpenFOAM quad matching and topology replay | CUDA | CPU |
| Raw chunks, cell matching, residual packing, compression and final verification | CPU | CPU |

Binary STL storage is enabled by default. Use `talos config codec.ugrid true` for UGRID or `talos config codec.polymesh_delta true` for OpenFOAM deltas. The normal file, size and savings checks still apply. Existing layouts can be reused without running an encoder. See [configuration](/reference/configuration/) for the codec settings.

## Build the optional plugins

Run the relevant commands from the root of a trusted [TalosCI source checkout](https://github.com/tanmaysheoran/talosci) matching your installation. These Linux examples use absolute paths. Only the environment of the process running Talos can name a native library. Keep it outside repositories writable by other users. Restart a running server after changing its environment.

### Vulkan

Install a Vulkan driver and a current stable Rust toolchain (1.88 or newer). Build either library independently. The default installation includes neither wgpu nor the shader compiler.

```bash
export CARGO_TARGET_DIR="$HOME/.cache/talosci/gpu-build"
cargo build --locked --release --manifest-path crates/talos-vulkan/Cargo.toml
export TALOS_UGRID_VULKAN="$CARGO_TARGET_DIR/release/libtalos_vulkan.so"

cargo build --locked --release --lib --manifest-path research/benchmarks/gpu_grouping/Cargo.toml
export TALOS_STL_VULKAN="$CARGO_TARGET_DIR/release/libtalos_stl_vulkan.so"

talos config --global compute.backend vulkan
talos config --global compute.gpu true
talos gpu
```

Both plugins select a hardware adapter. The STL plugin also needs subgroups, timestamp queries and room for its storage buffers. Selecting Vulkan keeps OpenFOAM processing on CPU. `talos gpu --build` is CUDA-only.

### CUDA

On Linux with an NVIDIA GPU, driver and CUDA Toolkit, Talos compiles its four embedded UGRID and OpenFOAM sources on first eligible use. The cache key includes those sources. To rebuild after switching devices:

```bash
talos config --global compute.backend cuda
talos gpu --build
```

Check `talos gpu` first if the project has a backend override. The binary STL ranker uses CUDA/CUB and has its own build:

```bash
mkdir -p "$HOME/.cache/talosci"
export TALOS_STL_CUDA="$HOME/.cache/talosci/libtalos_stl_cuda.so"
nvcc -O3 -std=c++17 -arch=native --shared -Xcompiler -fPIC \
  research/benchmarks/gpu_grouping/rank.cu -o "$TALOS_STL_CUDA"
```

The existing `TALOS_UGRID_CUDA` and `TALOS_POLYMESH_CUDA` variables can still override the embedded library. For compatibility, those two explicit paths can request acceleration when permission is unset. Setting `compute.gpu false` or passing `--no-gpu` disables them. The new STL and Vulkan plugins require GPU permission.

## Check what ran

`talos gpu` reports the effective settings and checks configured file paths. It does not test the device. Check stderr after an eligible `talos add --gpu ...` for accepted calls and CPU retries. A missing path can mean there was no GPU work to count. A configured library that fails to load, declines a call or returns an invalid ranking causes a CPU retry. Talos never falls through to the other GPU backend. A failed final content hash check blocks publication.

For STL, the GPU returns a sorted vertex dictionary and faces expressed as ranks. Rust checks the dictionary, face order, original file indices, cyclic rotations and every source vertex before using a bitmap to assign local indices. The plugin limit is four million triangles and 2,097,152 distinct vertices per file. Device limits can be lower. Smaller files can cost more to transfer than they save.

The [STL study](https://talosci.com/research/gpu-stl/) compares four CPU paths, CUDA and Vulkan on a T4. The 966 binary encodes restored exactly. Those times cover warm in-memory experiments. The [OpenFOAM study](/handbook/benchmark/) measures complete repository operations separately.

## Four workers and four streams mean different things

Rayon schedules Rust tasks across a pool of CPU workers. The OpenFOAM T4 VM exposed two logical CPUs. We used four workers, so some tasks could wait for I/O while others ran. Four workers don’t create four physical cores. Raw and UGRID batches are capped at four, and some bookkeeping stays serial.

For CUDA checkout of OpenFOAM topology, Talos uploads the base topology and inverse maps once. Four reusable CUDA streams accept independent blocks of up to 65,536 faces each. A prefix scan converts polygon lengths into write offsets. For example, lengths `4, 3, 4` give ends `4, 7, 11`. A segmented scan carries previous-cell predictions only until the next absolute predictor. Each block starts fresh.

The streams allow overlap. How much overlap actually occurs depends on the host and device. Results return in file order. If a device allocation or call fails, Rust can retry the stage on CPU. The committed bytes remain readable on a CPU-only computer.

<span class="source-note">crates/talos-core/src/gpu.rs · crates/talos-core/src/mesh/ranked.rs · crates/talos-core/src/cuda.rs · crates/talos-vulkan/ · research/benchmarks/gpu_grouping/</span>
