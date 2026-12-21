---
title: Workspace and history
description: Use linked and sparse checkouts, trace historical changes, and locate simulation regressions.
---

## Parallel work on one repository

```bash
talos branch aero-trial HEAD
talos worktree add ../aero-trial aero-trial
talos worktree list
cd ../aero-trial
talos status
```

Each worktree has its own checked-out revision, staging, working files, sparse settings, and recovery state. The content store, audit ledger, project config, branch names, tags, and locks are shared. A branch can be checked out in only one worktree. To inspect the same revision in two places, omit the revision when adding a worktree or use `--detach`.

Choose an empty directory outside the other worktrees. Keep the primary repository at its registered location while linked worktrees exist. `talos worktree remove PATH` unregisters a clean linked worktree and leaves its files in place. The primary index migrates existing v1 and v2 indexes with a backup at `.talos/index.sqlite.pre-v3.bak`.

## Materialize selected paths

```bash
talos sparse-checkout set cad/front-wing 'studies/2026/**'
talos status
talos restore cad/rear-wing/assembly.step
talos sparse-checkout disable
```

Literal paths include their descendants. Glob patterns use repository-relative forward slashes; quote globs to keep your shell from expanding them. Excluded artifacts remain tracked, and `add` does not stage their absence as a deletion. An explicit restore or hydrate can materialize an excluded path until your next checkout. Sparse rules and the `--lazy` checkout option are independent: bulk hydrate skips sparse-excluded paths.

On POSIX filesystems, Talos preserves whether any executable bit is set and restores executable files with mode `0755`. Symbolic links are stored as their relative target text. Talos rejects targets that escape the workspace, enter `.talos` or `.git`, or traverse another symbolic link. Relative links to a missing path are allowed. When you move a link, Talos keeps its target text and checks that it is safe at the new location.

Ignore rules come from root and nested `.talosignore` files. Later rules in a file take precedence; deeper files override parent rules. Prefix a rule with `!` to reinclude a path, `/` to anchor it to the ignore file's directory, or end it with `/` to match directories. Negation can reinclude files within ignored directories. Rules apply to untracked paths; `add` still stages updates and removals for tracked paths and files already staged as additions. Repository metadata always stays ignored.

## Trace snapshots without switching branches

```bash
talos blame params/vehicle.yaml --rev HEAD~1
talos parameter-history params/vehicle.yaml suspension.travel --rev v1..HEAD
talos parameter-history params/vehicle.yaml /suspension/travel --json
talos grep 'wheelbase_mm' v1..HEAD --path params
```

Blame attributes the entire artifact revision. It follows unchanged content through an unambiguous rename and reports the introducing snapshot, original path, and author. For a replacement, it reports the replacing snapshot. Parameter history walks first-parent changes, shows both values and author, and distinguishes a missing key from a key with a `null` value in JSON output. Historical `grep` searches literal lines in stored UTF-8 text, excluding the base and its ancestors in a range.

## Find a failing simulation

```bash
talos bisect start validated-baseline HEAD --max-runs 8
talos bisect run --profile fast --max-atr 0.25 --timeout 180 --steps 2
talos bisect status
talos bisect run
talos bisect reset
```

Use known passing and failing endpoints on the same first-parent history. Binary search assumes the tested outcome changes from passing to failing once within that interval. The pipeline probe runs the selected `talos.yaml` profile offline and classifies it by its gate result. It requires the `ci` component. Alternatively, run `talos bisect run -- PROGRAM ARG...` with a deterministic program that exits `0` for passing or `1` for failing.

Every attempt uses a private checkout of one candidate and charges one run before it starts. Timeouts, interruptions, skipped gates, and unexpected failures leave the candidate undecided. Running again uses the persisted command or profile and retries the candidate if the budget allows. The original worktree is unaffected. A result with `status: exhausted` reports the remaining interval rather than guessing the first failure. The scratch repository contains the candidate's tracked data; use a self-contained profile with offline inputs and gates that do not require derivations from other revisions.

## Rebase with merge parents

Check out the topic branch and run `talos rebase --rebase-merges main`. Talos replays each branch of the selected history and maps each merge parent to its replacement in order. At a merge, Talos applies changes from the rewritten parents to the original merge result, retaining existing resolutions and surfacing new conflicts. Use `--onto REV` to choose a different base.

If the replay pauses on a conflict, resolve the files with `talos resolve` or `talos add`, then run `talos rebase --continue`. Use `talos rebase --abort` to restore the original checkout and graph. The topic branch only advances after the complete replay. Merge-preserving rebase is separate from interactive editing and does not support skipping graph nodes. Changed engineering inputs need fresh validation.
