---
title: Transfer performance
description: Compare HTTPS request counts and timings for push, clone and fetch, see how pushes scale with history, and when checkout and integrity checks use less disk space.
sidebar:
  order: 10.5
---

Pushing one changed file took **274 HTTPS requests in legacy mode and 10 with batching**. The median time fell from 1,409 ms to 346 ms. Fetching the same edit took six requests in either mode, and longer runs found little difference in time. In a separate local test, a recent change made small pushes to a long history [8 to 13 times faster](#small-pushes-to-a-long-history).

Talos now batches transfers by default on compatible HTTPS servers. The client checks support for each operation and falls back to legacy requests when the server lacks support. The measurements below come from one machine. The [local disk savings](#local-disk-use) apply offline with the default settings.

## Choose the operation

- **Check whether a branch moved.** Run `talos fetch --check-tip origin main`. This compares the remote tip with your tracking ref without changing it. Even a matching tip leaves the stored history unverified.
- **Download and verify history.** Run `talos fetch origin main`. This updates tracking without checking out the new files.
- **Download only part of a project.** Use a [shallow or filtered clone](/handbook/interchange/#hosted-transfers) when you need fewer revisions or want to defer file contents. Batching groups requests for the selected data. A filter changes which data you receive.

## Hosted HTTPS measurements

Each row shows **legacy → batch**. Times are medians in milliseconds. Request counts were the same in all four runs of each mode.

| Operation | Requests | Time (ms) |
| --- | ---: | ---: |
| Initial push | 332 → 9 | 6,090 → 2,288 |
| Full clone | 200 → 6 | 5,769 → 3,372 |
| One-file push | 274 → 10 | 1,409 → 346 |
| Repeat push | 270 → 7 | 1,215 → 187 |
| Fetch edit | 6 → 6 | 98 → 222 (see below) |
| Repeat fetch | 1 → 1 | 50 → 57 |

Both modes reported 9,559 payload bytes for the one-file push, including the records describing the change. When we pushed the same revision again, both reported zero new payload bytes. The client still had to check what the server held. Batching let it ask about many objects, layouts and chunks in one request.

Fetching the edit took longer with batching in three of these four pairs. A [longer comparison](https://github.com/tanmaysheoran/talosci/blob/main/research/benchmarks/hosted_pairs/README.md#small-fetches) did not repeat that gap. Over 100 pairs without disk waits, batching added about 5 ms (8%). Over 60 pairs on an SSD, the difference was smaller than the normal variation of disk writes.

### How we measured

We used a release build at [66a7ab1](https://github.com/tanmaysheoran/talosci/commit/66a7ab1) with 64 generated 16 KiB files and the ignore file. The edit replaced one file with a nine-byte line. We ran four pairs over loopback HTTPS, alternating which mode went first. The transfer reports matched. We checked the fetched bytes and audit history outside the timers.

These times exclude CLI startup. The client and server shared a host, so the results cannot predict timings across a team’s network or on a large mesh history. See the [six-wave study](https://talosci.com/research/transfer-performance/) and [paired HTTPS samples (CSV)](https://talosci.com/research/transfer-performance/https.csv).

### Small pushes to a long history

Before a branch moves, the server verifies everything the new revision depends on, including files that haven’t changed. Talos used to visit the same files again for every snapshot in the history. Now it visits each one once. The server also reads each stored file once per push instead of twice.

We compared the versions before and after this change on a generated history of 151 snapshots with 64 files each. Every writer committed one 4 KiB edit and pushed to their own branch, all at the same moment. The repeat push had nothing new to send. Times are medians until the last writer finished.

| Writers | Operation | Before (ms) | After (ms) |
| --- | --- | ---: | ---: |
| 1 | Push | 3,027 | 369 |
| 1 | Repeat push | 2,918 | 262 |
| 3 | Push | 8,022 | 872 |
| 3 | Repeat push | 7,846 | 591 |

These are 14 pairs with one writer and 10 with three, over loopback HTTPS on an ext4 SSD. The time saved grows with the number of files and snapshots, so expect less on a short history. Both versions sent the same data. See the [method and intervals](https://github.com/tanmaysheoran/talosci/blob/main/research/benchmarks/hosted_pairs/README.md#small-pushes-to-a-long-history).

Update the client and the server to get the full gain. There is nothing to configure. Server operators can [restore the extra read](https://github.com/tanmaysheoran/talosci/blob/main/docs/DEPLOYMENT.md#server-experiments) if they need to.

### Compare modes on a test server

Use an HTTPS test server with accounts enabled. Check the [server capabilities](https://github.com/tanmaysheoran/talosci/blob/main/docs/DEPLOYMENT.md#testing-hosted-batch-transfers) if you have an older installation or a custom configuration. Use the same project at a fixed revision and two unused destination paths. Replace the example URL with the project URL.

```sh
time env TALOS_TRANSFER_MODE=legacy talos clone https://talos.example.com/model ./model-legacy
time env TALOS_TRANSFER_MODE=batch talos clone https://talos.example.com/model ./model-batch
```

Use `batch` for this comparison so an unsupported server stops the test. The [default auto mode](/reference/configuration/#hosted-https-transfers) can fall back to legacy. Check that both clones restored the same files and branch tips. Repeat with fresh paths and reverse the order to reduce the effect of warm caches. The shell’s elapsed time includes CLI startup.

## Local disk use

These separate Linux tests used ext4 and five samples per build. The table compares medians before and after the local changes, from `3fc54dd` to `e592605`.

| Measurement | Before | After |
| --- | ---: | ---: |
| Padded file on disk | 64 MiB | 1 MiB |
| Random file on disk | 64 MiB | 64 MiB |
| Integrity check time | 319 ms | 76 ms |
| Sampled peak temporary space | 16.3 MiB | 296 KiB |

**Checkout.** On Unix, Talos can leave zero-filled regions of a [raw file](/handbook/raw/) unallocated on filesystems that support sparse files. The padded file still read back byte for byte at its full size. The random file had no comparable savings. This happens automatically and is separate from [sparse checkout](/handbook/workspace-history/), which selects paths.

**Integrity checks.** On the generated test repository, `talos fsck` streamed raw data through verification without writing a full reconstructed copy. Sampling can miss short peaks. OpenFOAM topology deltas still need space for the base, patch and reconstructed files. See [temporary space requirements](/handbook/interchange/#check-stored-data) and the [local samples (CSV)](https://talosci.com/research/transfer-performance/local.csv).
