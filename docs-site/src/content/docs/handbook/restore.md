---
title: Restore & sync
description: How checkout reconstructs exact bytes, how lazy files work, how remotes exchange data, and what garbage collection protects.
sidebar:
  order: 4
---

Checkout starts at the requested snapshot. For each file, Talos resolves its layout, reads the referenced chunks, checks them against their IDs and runs the corresponding decoder. It verifies the reconstructed file against the expected identity before publishing it. A missing or corrupt dependency is an error.

## Why a checkout can be slower than a copy

Restoring an OpenFOAM delta requires reading the old streams and the patch, decompressing them, reconstructing the connectivity and writing a full new mesh. You saved space at rest. You still need to write every byte the solver will read.

On Unix, checkout can leave zero-filled regions of raw files as holes on a filesystem that supports sparse files. The file keeps its full length and reads back identically. See the [local disk measurements](/handbook/transfer-performance/#local-disk-use) for padded and random data.

**Lazy checkout** — Mark an artifact lazy when staging, or let the configured size threshold do it. With a lazy checkout its path can remain unmaterialized. `talos hydrate PATH` brings it back. Status distinguishes this from a deletion.

**Remote sync** — Local or network filesystems, S3-compatible storage including R2, and hosted HTTP remotes exchange reachable objects and chunks. Push reuses content already present. Pull and clone bring history to another workspace. Readers need support for each referenced codec.

**Garbage collection** — GC starts with `HEAD`, refs and extra roots such as open reviews. It protects staged files and active conflicts, walks ancestors, trees and derivations, then marks layouts and chunks. The sweep can remove unreachable data. A live delta keeps the raw chunks it depends on.

<span class="source-note">crates/talos-core/src/repo/mod.rs · crates/talos-core/src/remote/</span>

## Upgrade and recovery

Before upgrading, stop writers and back up the entire project, including the hidden `.talos` directory and its object store. Existing unversioned indexes get a SQLite backup at `.talos/index.sqlite.pre-v1.bak` on first migration. The upgrade seeds reference history from the tips it can observe. Earlier movements cannot be reconstructed from this log.

The worktree and file-mode migration backs up existing v1 and v2 indexes at `.talos/index.sqlite.pre-v3.bak`. Restore that index with the corresponding original workspace and metadata backup if rolling back. Linked worktrees depend on the primary index: back up the primary repository and each linked worktree's local `.talos` recovery state together with their files.

Use TalosCI 0.2.1 or later, which supports **index schema v3**. Earlier builds cannot safely write upgraded repositories. Upgrade every writer before sharing filesystem or object-store remotes. To roll back, stop all clients and restore the complete pre-upgrade backup into a separate directory. Mixing index, audit and object store generations risks losing dependencies.

Checkout refuses untracked collisions and unsafe symlinks even with `--force`. That flag permits discarding tracked changes. Save them with `talos stash push -u` first. A transition needs space for changed files and a filesystem supporting local hard links. Reopen after an interruption. If Talos reports an external edit, copy or move that version somewhere safe, leave `.talos/transition` intact and reopen. For a pending merge, including a legacy `MERGE_HEAD`, resolve and continue or use `talos merge --abort`.

Use `talos reflog --all` and create a rescue branch at the desired snapshot before collection. The default recovery window is 30 days from displacement. Set it with `talos config gc.retention_days 60`. Preview a sweep with `talos gc --dry-run`. Immediate pruning with `--prune=now` bypasses retention and requires confirmation for deletion. Live dependencies stay protected. Hosted collection requires administrator access.

## If a storage write fails

An error such as `could not sync directory …` means the operating system did not confirm that a write is safe. The branch keeps its previous value unless the message says that the change was recorded. A file may still be visible in `.talos/store`. Leave it there: the next successful command checks it and confirms it.

| What you see | What to do first | Before you write again |
| --- | --- | --- |
| Disk or quota is full | Stop writers and free unrelated space | Run `talos fsck`, then repeat the command |
| Permission denied or read-only filesystem | Check the owner and the mount of the repository and its shared store | Correct the mount, then repeat the command |
| Directory sync is not supported | Check the filesystem type and mount options | Move the repository or remote to a filesystem that supports it. There is no option to skip the sync |
| Input/output error | Stop writers, save the system logs and check the drive | Verify or restore on healthy storage. Repeating the command is not enough |
| The change was recorded | Run `talos status` and `talos log` | Continue from the recorded result. Don’t repeat the operation |
| A push ended without a clear answer | Fetch and compare the remote branch | Push again only if the branch still has its old value |

`talos fsck --json` is read-only and lists what is missing. It shows that content is present and intact at that moment. It doesn’t sync anything. A hosted server answers a storage failure with status 500 and a reference that identifies the full entry in the server log.

Upgrade every program that writes to a shared repository or remote, including SSH hosts and hosted servers. An older writer can still leave files that were never confirmed.

## Shared storage

On shared filesystems, writers need atomic directory creation and rename. If a writer dies while holding a remote ref lock, verify it has stopped before clearing its stale lock directory. S3-compatible services must enforce conditional creation and matching ETags. Hosted HTTP requires a server supporting the requested capabilities. Independent writes with storage credentials can bypass client-side protection. Use a hosted service for authoritative branch policy.
