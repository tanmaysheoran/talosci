---
title: Moving and verifying releases
description: Check repository integrity, move Git and Talos histories, exchange changes and publish engineering releases online or offline.
---

## Check stored data

`talos fsck` checks refs and HEAD, stored objects, index relationships, reconstructed layout bytes and chunk frames. It exits nonzero when it finds corruption. `--json` separates `errors` from `deferred` dependencies: recorded shallow or filtered data and lazy-only history from a configured legacy remote. Marking a local file lazy does not excuse a missing chunk, and hydrated files in linked worktrees still require their chunks. The checker uses a temporary copy of the SQLite index; it does not perform recovery, repair or network requests.

On Unix, use `TMPDIR` to choose a writable temporary filesystem outside both
the current worktree and the main repository tree. Raw layouts are verified
without writing a reconstructed file, and points deltas need scratch for inputs
only. OpenFOAM topology deltas still need peak space for the base files, patch,
and all sibling outputs (faces, owner and neighbour). If `fsck` reports
insufficient scratch space, use a larger temporary filesystem and rerun it.

## Checking a branch tip

Use `talos fetch --check-tip origin main` to compare the current remote tip with the locally recorded `origin/main`. This works with built-in hosted, SSH and filesystem remotes. Supply both the configured remote and the branch. The result is `same`, `different` or `untracked`. Add `--json` for the two snapshot IDs and `verified: false`.

A matching tip says nothing about missing, lazy or damaged data. This check leaves tracking refs, local branches, staging and working files alone. Run `talos fetch origin main` to download and verify the history. Use a separate invocation for `--all`, `--tags`, `--prune`, `--lazy`, `--deepen` or `--unshallow`.

## Convert a Git repository

```sh
talos git import ./git-project ./talos-project
cd talos-project
talos git export ../round-trip.git
```

Use a complete local Git repository with a resolvable `HEAD` and an unused destination path. Run `git fetch --unshallow` in a shallow source before importing. Conversion preserves regular file bytes, executable modes, and safe relative symbolic links, as well as author identities, author timestamps, commit messages, branch names, merge parent order, and tags pointing directly to commits. Links must stay within the tree, avoid metadata directories, and cannot traverse another symlink. Unsafe links stop conversion before it creates the destination. Export creates a bare Git repository. Each command prints JSON with `commits`, `refs` and `losses` for review.

The stable correspondence is the printed ID map. Git and Talos use different identity formats; a Git export synthesizes committer metadata from the author. Git signatures, notes, remote-tracking refs, reflogs and Git submodule entries do not survive this conversion. Import reports omitted entries and any Git commits that differ only in metadata Talos does not represent. Import requires UTF-8 Git paths, link targets and commit metadata. Talos storage encodings, audit records, derivations, gates, attached signatures and other Talos-only metadata do not become Git commit data. Use a Talos bundle when moving a Talos release.

## Publish over SSH

Install `talos` on both hosts; the SSH account needs `talos` on its non-interactive `PATH` and read/write access to the chosen CAS directory. Add the server’s verified host key to your OpenSSH `known_hosts`, then use a normal key or agent:

```sh
talos remote add origin ssh://engineer@hpc.example.org:22/data/team/cas
talos remote refs origin
talos push origin main
talos fetch origin main
talos clone ssh://engineer@hpc.example.org/data/team/cas
```

The remote path is an absolute CAS directory, not a working repository. The OpenSSH session provides authentication, encryption and host-key verification. The destination validates the uploaded graph and conditionally replaces its ref. A stale lease or competing publication fails, and `main` and `master` reject leased history replacements. SSH is disabled in offline repositories. Access controls and SSH account provisioning are managed on the host.

## Clone selected history

```sh
talos clone --depth 2 --filter blob:none /mnt/storage/model-cas ./model
cd model
talos hydrate reference/mesh.ugrid
talos fetch --deepen 4
talos fetch --unshallow
```

`--depth` counts generations inclusively from the tip, across all merge parents. `blob:none` fetches metadata and omits chunk bodies; use `hydrate` to fetch and materialize selected paths. These options work for filesystem, SSH and opted-in hosted remotes. Deepening uses the recorded tracking tip, preserves existing object IDs and does not change the working tree. `--unshallow` downloads the full closure for that tip, including chunks. Use regular `fetch` to discover newly published tips. Some operations that require a complete graph, such as garbage collection, refuse to proceed while parents are missing.

### Hosted transfers

The built-in HTTPS client defaults to `TALOS_TRANSFER_MODE=auto`. It batches ordinary transfers when the server supports the operation and falls back to legacy requests when support is missing. Use [the transfer settings](/reference/configuration/#hosted-https-transfers) to require batching or force legacy mode. In [four paired runs on one machine](/handbook/transfer-performance/#hosted-https-measurements), batching reduced requests for pushes and full clones. Fetching a single edit used the same number of requests and took longer at the median.

The server checks path locks when you change an executable bit, including when the file contents stay the same. If someone else holds the lock, coordinate with them before pushing. If the server reports a published branch or tag with audit recovery pending, fetch and check the remote reference. Ask the operator to verify the audit history before you push again. Server operators can test grouped chunk writes and publication checks independently. Both experiments default off and use the existing client commands.

A normal hosted clone still fetches the other advertised branches even when you specify `--branch`. Use a depth or a filter to select just one branch. An explicit subset requires `auto` or `batch` and a server advertising `subset-v1`. This extra server capability stays off by default. An unsupported subset fails before the destination is initialized.

```sh
talos clone https://talos.example.com/model ./model --branch main --depth 1 --filter blob:none
cd model
talos hydrate geometry/wing.stl
talos fetch --deepen 2
talos fetch --unshallow
talos hydrate
```

Pass exact tracked file names to `hydrate`. Deepening extends the recorded tip and preserves filtering. Unshallowing acquires all data for the recorded history. Neither step checks out new files. Run `hydrate` to materialize remaining deferred files in the current checkout. Ordinary fetch can widen a partial clone by acquiring full history and payloads, including other branches if you omit the branch. Use `fetch --unshallow` to retire the subset policy explicitly.

If a push reports an uncertain remote update, fetch and inspect the remote state before trying again. A successful fetch can also be followed by a failed pull if a local edit blocks integration. Check `talos status` before resolving the conflict.

## Validate changes and install a custom driver

```sh
talos extension approve validator gates /opt/engineering/talos-validator
talos extension approve driver 'data/*.txt' /opt/engineering/merge-data
talos extension revoke driver 'data/*.txt'
```

Approvals are local to the repository, hash the approved executable, and never transfer with a clone or a bundle. An edited executable must be approved again. A validator receives a JSON document containing `protocol`, `phase`, `id`, `snapshot` and `tree` on standard input. Nonzero exit rejects snapshot creation or publication. Drivers match local glob rules for paths needing a text or structured three-way merge. A driver receives the filenames `base`, `ours`, `theirs`, and returns the merged bytes on standard output. `TALOS_PATH` identifies the path and `TALOS_BASE_MISSING=1` distinguishes an absent base from an empty file. A failed driver or multiple matches stops the merge before publication.

Talos starts each approved program in a temporary directory with a cleared environment (keeping `PATH`). Approval is for trusted native code running as the invoking user. The scratch directory is not an operating-system sandbox.

## Sign, archive, and move a release offline

```sh
talos tag -a -m "Validated release" v1
talos signature sign tag v1 engineer@example.org ~/.ssh/release_ed25519 > v1.sig.json
talos signature trust engineer@example.org ~/.ssh/release_ed25519.pub
talos signature verify tag v1 --record v1.sig.json
talos archive v1 release.tar
talos bundle create v1 release.tlb
talos bundle verify release.tlb
talos bundle restore release.tlb ./restored
```

Use `snapshot` instead of `tag` to sign an exact snapshot ID or revision. OpenSSH detached signatures bind the principal and exact subject, including a tag’s annotation, without changing object IDs. Verifiers maintain their own local trusted keys. `signature untrust PRINCIPAL` removes that principal’s local keys; unsigned, tampered and untrusted subjects are distinct verification failures. Signature records can be moved separately or carried in a bundle for the selected tag and snapshot. Moving a bundle does not move its trust configuration.

The tar archive contains workspace files with no Talos metadata. A bundle contains the selected release, its ancestor snapshots, referenced derivations, storage layouts and chunks, plus the selected tag and detached release records when present. It validates a versioned manifest, transfer checksum and dependency graph before publishing a new offline repository. External submodule sources are independent repositories; bundle those separately for air-gapped assembly restore. Archive creation uses the system `tar`; Git conversion and SSH operations use the installed `git`, `ssh` and `ssh-keygen` tools respectively.

## Restore a pinned assembly

```sh
talos submodule pin nose wing ../wing v2
talos commit -m "Pin nose assembly"
talos submodule restore ./assembled \
  --source wing=../wing --source fasteners=../fasteners
```

The tracked `.talosmodules` manifest contains a mount path, a local source alias and an exact snapshot ID per component. Source locations are supplied explicitly at restore time; they are never followed from tracked data. Restore writes to a new directory and recursively resolves pins regardless of the source’s checked-out branch. It rejects overlapping mounts, missing sources and repository dependency cycles, including cycles through historical pins.

## Exchange a portable text patch

```sh
talos patch export BASE TARGET changes.tpatch
talos patch apply changes.tpatch
```

The versioned UTF-8 exchange file wraps unified diff hunks with exact BLAKE3 preimage and postimage hashes. It supports ordinary text additions, modifications and deletions, including CRLF, empty files and files without a trailing newline. Talos checks every affected index and workspace path before staging the changes in one workspace transition. Any stale context, untracked collision, lock or result mismatch refuses the patch. Binary engineering files and mode changes belong in a bundle.
