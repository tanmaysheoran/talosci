# Paired hosted transfers

Compare two ways of moving the same data between a Talos client and server. The
client and server run as separate processes over loopback HTTPS. Use this for
small operations, where a few samples can hide or invent a difference.

| Comparison | First arm | Second arm |
| --- | --- | --- |
| `fetch` | Legacy fetch of one edited file | Batch fetch of the same edit |
| `group` | Push with one-by-one chunk installation | Push with `TALOS_GROUP_INSTALL` |
| `preflight` | Push with `TALOS_PUBLICATION_PREFLIGHT=0` | Push with the default checks |

Use Python 3.13 with the server dependencies, `openssl` and a release build of
the matching native extension. Stop other builds first. From the project root:

```sh
PYTHONPATH=research/benchmarks python -m hosted_pairs.pairs fetch --pairs 30 --root /path/on/the/disk
```

The command creates a private folder under `--root` and removes it at the end. It
prints one JSON line with every sample, both medians, the median paired ratio and
a 95% bootstrap interval. A ratio below 1 favors the second arm. If the interval
includes 1, the run does not show a difference.

Each pair changes which arm goes first. The first pair is a warm-up and is
excluded. A run fails if the transfer reports differ. Push comparisons also
clone both servers and compare every file.

## Small fetches

The [first comparison](../transfer_study/README.md#hosted-transfer-diagnostics)
had four pairs and reported 98 ms for legacy and 222 ms for batch. These longer
series on 2026-12-25 used 64 files of 16 KiB, a one-line edit and six requests in
both modes.

| Storage | Pairs | Legacy median ms | Batch median ms | Paired ratio (95% interval) |
| --- | ---: | ---: | ---: | ---: |
| Memory (tmpfs) | 100 | 66.6 | 71.4 | 1.08 (1.07–1.08) |
| SSD, ext4 | 60 | 165.5 | 167.7 | 1.06 (0.78–1.36) |

Without disk waits, a batch fetch costs about 5 ms more. On the SSD that cost
disappears into the variation of disk syncs. The earlier gap of 124 ms did not
repeat. These are loopback results from one machine. A network adds the same
number of round trips to both modes.

## Server settings

Twelve pairs per row on the same SSD, 2026-12-25. Both servers restored every file.

| Setting | New files per push | Push ratio (95% interval) | Repeat push ratio (95% interval) |
| --- | ---: | ---: | ---: |
| `group` | 32 × 16 KiB | 0.98 (0.92–1.03) | 1.00 (0.98–1.03) |
| `group` | 32 × 200,000 bytes | 0.98 (0.91–1.03) | 1.01 (0.98–1.03) |
| `preflight` | 16 × 16 KiB | 0.90 (0.84–0.99) | 0.74 (0.62–0.79) |

Grouped installation showed no gain. It saves directory syncs only when chunks
share a folder, and chunk folders come from the hash. In a direct test 64 chunks
used 64 folders and 400 chunks used 400. Publication preflight made pushes about
10% faster and repeat pushes about 26% faster in this small history. Those rows
predate the changes below, when the setting was off by default.

## Small pushes to a long history

`hosted_pairs.history` compares two versions of Talos. Each version needs a folder
holding the `talos_ci` package and its own release build of the native extension.

```sh
PYTHONPATH=research/benchmarks:/path/to/new python -m hosted_pairs.history \
  --before /path/to/old --after /path/to/new --writers 3 --root /path/on/the/disk
```

Both servers start from a copy of one generated history, in which four branches
edit different files and merge every twelve commits. Each writer has its own
clone and branch. A pair commits one 4 KiB edit per writer, pushes them all at the
same moment and then repeats the push with nothing new to send. The time ends when
the last writer finishes. A run fails if the transfer counters differ or a server
does not name the pushed snapshots.

Results on an ext4 SSD, 2026-12-25, with 151 snapshots of 64 files. *Before* is
`3d773a9` plus the unrelated time zone changes. *After* walks shared files once,
checks each historical path once and reads each stored file once per push.

| Writers | Pairs | Operation | Before median ms | After median ms | Paired ratio (95% interval) |
| ---: | ---: | --- | ---: | ---: | ---: |
| 1 | 14 | Push | 3,027 | 369 | 0.122 (0.116–0.125) |
| 1 | 14 | Repeat push | 2,918 | 262 | 0.089 (0.088–0.090) |
| 3 | 10 | Push | 8,022 | 872 | 0.107 (0.098–0.113) |
| 3 | 10 | Repeat push | 7,846 | 591 | 0.075 (0.072–0.076) |

Most of the old time went to checking the same paths again in every snapshot, so
the gain grows with files × snapshots and is smaller for short histories. A push
still reads and verifies all stored history before the branch moves.
