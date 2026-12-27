---
title: Configuration
description: Global and repository settings for identity, GPU acceleration, mesh codecs, lazy checkout and remotes.
sidebar:
  order: 3
---

Talos uses a global config in `~/.config/talos/config.toml` for machine-wide defaults and a repository config in `.talos/config.toml` for per-project settings. Use `talos config --help` to see the keys accepted by your installed version.

## Inspect and set values

```bash
talos config --list
talos config user.name "A. Engineer"
talos config user.email "engineer@example.com"

# Machine-wide default:
talos config --global compute.gpu true

# Repository codec switches:
talos config codec.ugrid true
talos config codec.adaptive true
talos config codec.polymesh_delta true

# Remove a key (fall back to the inherited value):
talos config --unset compute.gpu
```

Repository settings override the global default where both exist. For `compute.gpu`, a command-line `--gpu` or `--no-gpu` flag takes priority over both.

## Keys

| Key | Where to set it | Scope | Purpose |
| --- | --- | --- | --- |
| `gc.retention_days` | `talos config` | Repository | Days to retain abandoned revisions and dropped stashes, default 30 |
| `core.editor` | `talos config` | Global or repository | Interactive rebase editor, falling back to VISUAL then EDITOR |
| `user.name` | `talos config` | Global or repository | Author name recorded in commits |
| `user.email` | `talos config` | Global or repository | Author email recorded in commits |
| `history.record_offset` | `talos config` | Global or repository | Record your UTC offset in new commits, on by default |
| `compute.gpu` | `talos config` | Global or repository | Allow GPU processing for eligible operations, off by default |
| `compute.backend` | `talos config` | Global or repository | Select `cuda` (default) or `vulkan` independently of GPU permission |
| `codec.ugrid` | `talos config` | Repository | Opt in to `ugrid-v1` for eligible AFLR3 volume meshes |
| `codec.adaptive` | `talos config` | Repository | Files that get structure-aware storage: `auto` (STEP, the default), `true` (every file) or `false` (none) |
| `codec.polymesh_delta` | `talos config` | Repository | Opt in to `polymesh-delta-v1` for eligible OpenFOAM meshes |
| `codec.mesh.enabled` | `.talos/config.toml` | Repository | Enable or disable STL `mesh-cells-v1` storage (enabled by default) |
| `codec.mesh.max_bytes` | `.talos/config.toml` | Repository | Size ceiling for mesh codec processing in bytes |

The two `codec.mesh` settings live in the `[codec.mesh]` TOML table rather than `talos config` keys:

```toml
[codec.mesh]
enabled = true
max_bytes = 2147483648
```

The normal mesh size window is above 64 KiB and up to 2 GiB by default. Files outside the window, unsupported headers, or transforms that do not save space take the raw path. Setting a lower `max_bytes` bounds memory for large STL or UGRID files without preventing them from being stored.

## Record your UTC offset

New commits you author store their time with your computer's UTC offset, so teammates can see what time it was for you. To store plain UTC instead:

```bash
talos config --global history.record_offset false
```

Leave out `--global` to change one repository. A repository setting overrides the global one.

The offset becomes a permanent part of each snapshot and is visible to everyone who can read the repository. It can suggest where you were working. Switching it off affects new commits only. Existing commits keep their timestamps and IDs. Commits you record for another author stay in UTC.

In the Workbench, commits, uploads and merges use your browser's offset. Untick **Record my UTC offset** when you commit or upload to stop sending it. That choice is saved in the browser, separately from this setting. A server never records its own offset.

## GPU preference and codec switches are separate

Use `talos config compute.backend vulkan` or `talos config compute.backend cuda` for this project. Use `--global` for the user’s machine default. Run `talos config --unset compute.backend` to inherit again. The equivalent TOML is:

```toml
[compute]
gpu = true
backend = "vulkan"
```

CUDA supports UGRID and OpenFOAM. Vulkan supports UGRID. Both have optional binary STL ranking libraries. GPU permission leaves the codec switches alone. Missing libraries and unsupported work use the CPU, with no automatic backend switch. See [plugin builds and troubleshooting](/handbook/compute/).

```bash
talos config compute.backend cuda
talos config --global compute.gpu true
talos config codec.polymesh_delta true
RAYON_NUM_THREADS=4 talos add --gpu case/constant/polyMesh
talos checkout --no-gpu main
```

`RAYON_NUM_THREADS` controls the CPU worker pool. Raw and UGRID batch sizes are capped separately.

## Hosted HTTPS transfers

Set `TALOS_TRANSFER_MODE` in the client environment. It applies to the built-in HTTP and HTTPS backend. Filesystem, SSH and S3 remotes keep their own transfer paths.

| Value | Behavior |
| --- | --- |
| `auto` (default) | Negotiate batching per operation. If a required capability is missing, use legacy requests before starting an ordinary transfer. |
| `legacy` | Use the original requests without negotiating batching. |
| `batch` | Require support for this operation. Stop if the server lacks a required capability. |

For example, to turn off batching for one fetch in a POSIX shell, run `TALOS_TRANSFER_MODE=legacy talos fetch origin main`.

Account servers advertise `batch-probe-v1` and `batch-read-v1` for downloads plus `batch-write-v1` for uploads by default when the native bindings support them. Set `TALOS_TRANSFER_CAPABILITIES` to replace that list on startup. An empty string disables batching. Unset the variable to restore the defaults.

The extra capability `subset-v1` stays off by default. A [shallow or filtered hosted clone](/handbook/interchange/#hosted-transfers) requires `auto` or `batch` plus `subset-v1`. An explicit subset never falls back to a full clone.

Leave `TALOS_GROUP_INSTALL` and `TALOS_PUBLICATION_PREFLIGHT` unset for normal use. The first is an experiment that stays off. The second is on, and `0` restores an extra read of every stored file before each push is published. Batching works independently of both. See [server setup and rollback](https://github.com/tanmaysheoran/talosci/blob/main/docs/DEPLOYMENT.md#testing-hosted-batch-transfers) and [how to compare modes](/handbook/transfer-performance/#compare-modes-on-a-test-server).

## OpenFOAM polyMesh merge policy

Configure grouped OpenFOAM `polyMesh` merge behavior under `[merge.mesh]` or via `talos config`:

```toml
[merge.mesh]
auto_merge = "independent"       # off | review | independent
overlapping_regions = "review"   # review | validated
require_validation = true        # mandatory; cannot be disabled
allow_local_remesh = false       # opt-in disjoint interior cavity replacement
allow_permutation = false        # opt-in verified label permutation matching
require_check_mesh = false       # true requires trusted external evidence
unknown_origin = "review"        # review | block
authoritative_paths = ["case/constant/polyMesh"]
```

With `unknown_origin = "block"`, a successful geometry check alone cannot authorize synthesis.
With `require_check_mesh = true`, synthesis and replacement stay blocked until a trusted
validator can bind a report to the exact reviewed files. This build provides native validation
and has no external report binding. Existing whole-side selections remain available for
eligible direct meshes. A stale generated mesh requires updated inputs and a validated replacement.

## Example projects

`talos init --example` and the Workbench's New project page list the examples that installed plugins provide. To offer your own, set `TALOS_EXAMPLES_DIR` to a directory that holds one folder per example, each with a `talos.yaml`. Yours takes precedence when the names match.

## Repository files

| File | Role |
| --- | --- |
| `.talos/config.toml` | Repository preferences, codec switches and remotes |
| `.talos/index.sqlite` | Refs, staging, locks and lookup tables |
| `.talos/store/objects/` | Content-addressed JSON objects (snapshots, trees, artifacts, layouts, derivations) |
| `.talos/store/chunks/` | Framed chunk payloads |
| `.talos/audit/ledger.sqlite` | Hash-chained audit events |

:::caution
Do not edit files inside `.talos/store/` directly. Use Talos commands for history, remotes and garbage collection so references and integrity checks stay consistent.
:::

For how the storage layer is organized, see [Content store](/handbook/store/) and [Restore & sync](/handbook/restore/).
