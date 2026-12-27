---
title: CLI reference
description: TalosCI commands grouped by task, with the options you are most likely to need and links to deeper guides.
sidebar:
  order: 2
---

Run `talos help` or `talos --help` to list commands. For a nested command, `talos help mesh verify` and `talos mesh verify --help` show the same options. Commands that depend on an optional component say which extra they need.

## Install and inspect the installation

| Command | Purpose |
| --- | --- |
| `talos version` | Print TalosCI and Rust core versions |
| `talos install [components...]` | List optional components or add them to an installed copy |
| `talos update [--check]` | Update TalosCI and keep the installed components, or check for an update |
| `talos gpu [--build]` | Show GPU permission, the selected backend and plugin status. `--build` rebuilds the CUDA plugin only |
| `talos config [--global] [KEY [VALUE]]` | Manage identity, GPU settings and repository codecs. Use `--list` to show configured keys or `--unset KEY` to remove one |

```bash
talos install
talos install cad mcp
talos update
talos gpu
```

`compute.backend` selects `cuda` (the default) or `vulkan`; the project value overrides the global value. GPU permission is separate: `compute.gpu` defaults to off, and `--gpu` or `--no-gpu` overrides it for commands that accept those flags. To select Vulkan for the current project, run `talos config compute.backend vulkan`; add `--global` to set the machine-wide preference.

CUDA can build its UGRID and OpenFOAM plugin automatically with `nvcc`; `talos gpu --build` rebuilds it. Set `TALOS_STL_CUDA` to an absolute plugin path to enable optional binary STL ranking. For Vulkan, build the plugins separately and point `TALOS_UGRID_VULKAN` or `TALOS_STL_VULKAN` to an absolute plugin path. OpenFOAM uses the CPU when Vulkan is selected. Missing or unavailable plugins fall back to CPU without switching GPU backends. See [Compute](/handbook/compute/) for build instructions.

## Repository history

| Command | Purpose |
| --- | --- |
| `talos init [path] [--example NAME] [--offline]` | Initialize a `.talos/` repository. `fsae-rear-wing` and `f1-rear-wing` come with the `motorsport` component |
| `talos status [--json]` | Show workspace state, active CAD locks and lazy or sparse-excluded artifacts |
| `talos add <paths...>` | Chunk, classify, encode and stage workspace files |
| `talos commit -m "message"` | Record staged changes as an immutable snapshot |
| `talos log` | Display snapshot history |
| `talos branch` | List, create or delete branches |
| `talos checkout <revision>` | Materialize a snapshot into the workspace |
| `talos hydrate [paths...]` | Materialize exact lazy paths, or all included paths when omitted |
| `talos diff [rev_a] [rev_b] [--heatmap] [--json]` | Compare workspace changes or revisions, with text, parameter and STL geometry diffs |
| `talos merge <branch>` | Three-way merge for YAML/JSON, CAD, and grouped OpenFOAM `polyMesh` directories (`--preview`, `--accept-auto`, `--export-inputs`, `--regenerate`) |
| `talos resolve <path>` | Resolve a file conflict or a grouped `polyMesh` conflict (`--region`, `--whole-mesh`, `--from-dir`, `--manual`) |
| `talos lock <path>` / `talos unlock <path>` | Coordinate edits to a shared binary CAD file |
| `talos gc [--dry-run]` | Remove unreachable chunks, objects and snapshots |

Useful `add` options:

| Option | Effect |
| --- | --- |
| `--encoding auto\|raw-cdc` | Use eligible specialized codecs, or force the raw chunking path |
| `--lazy` | Mark the staged artifact for lazy hydration |
| `--gpu` / `--no-gpu` | Override `compute.gpu` for this command; eligible work uses `compute.backend` |
| `--json` | Emit structured output |

```bash
talos add case/constant/polyMesh --encoding raw-cdc
talos diff main feat/high-df --heatmap
talos gc --dry-run
```

### Staging and inspection

| Command | Effect |
| --- | --- |
| `talos add -A` / `talos add -u` | Include new files and deletions, or update only tracked paths |
| `talos add -p PATH` | Choose UTF-8 hunks on files up to 8 MiB. Use y/n for one, s to split, a/d for the rest or q to stop. Stage CAD and meshes whole. |
| `talos unstage PATH` / `talos unstage --all` | Keep working files and undo selections |
| `talos diff` / `talos diff --staged [REV]` | Compare index to disk, or compare HEAD (or REV) to the index |
| `talos diff HEAD` / `talos diff A B` | Compare against disk or another snapshot. Use `--stat`, `--name-only`, `--json` or `-- PATH`. |
| `talos restore PATH` | Replace working bytes with staged content. Use `--source REV` to choose another snapshot or `--staged` to update only staging. |
| `talos reset REV` | Move HEAD and reset staging. `--soft` preserves the index. `--hard` also restores tracked files and records a private recovery snapshot in `talos reflog`. |
| `talos rm PATH` / `talos mv OLD NEW` | Stage removal or movement. Add `--cached` to rm to keep the local file. |
| `talos show REV` / `talos show REV:PATH --out NEWFILE` | Inspect metadata or export exact historical bytes to a new file |
| `talos log A..B --author NAME --since 2026-12-01 --grep flap -- PATH` | Combine optional reachability, author, time, message and file filters |
| `talos log --time local\|utc\|author` / `talos show --time ...` | Choose which clock the dates use |
| `talos blame PATH [--rev REV]` | Find who introduced an artifact revision, following exact renames |
| `talos parameter-history PATH KEY [--rev A..B]` | Show who changed a JSON/YAML value and what it changed from and to |
| `talos grep TEXT [REV\|A..B] [--path PATH]` | Search literal historical text without checking it out |
| `talos worktree add\|list\|remove` / `talos sparse-checkout set\|list\|disable` | Manage linked checkouts and choose which tracked paths to materialize |

References include branch names, tags, unique snapshot prefixes, `HEAD~2` for two first-parent steps, `HEAD^2` for the second parent and `HEAD@{2}` for a reflog entry.

### Dates and time zones

History is ordered by the instant of each commit, newest first, so every teammate sees the same order. Dates always show their UTC offset. The default is your computer's time zone. `--time utc` shows UTC and `--time author` shows the clock the author used. Commits record their author's offset unless it was [switched off](/reference/configuration/#record-your-utc-offset). Older native commits and those made with it off are stored in UTC, and the author view marks them as `UTC, or author offset not recorded`.

`--since` selects the same commits in every time zone. A date such as `2026-12-24` starts at midnight UTC. To use your own midnight, give the offset: `--since 2026-12-24T00:00:00+05:30`. `--json` keeps the stored timestamps.

### Recovery and history editing

- Inspect `talos reflog [REF]` or `talos reflog --all --json`. Use `talos branch rescue 'experiment@{0}'` to recover the latest tip after deleting experiment.
- Save private changes with `talos stash push -u -m "trial"`. Use `list`, `show`, `apply`, `pop`, `drop` or `clear`. The default selector is `stash@{0}`. Add `--index` to restore the staging split. A conflicted pop retains the stash.
- Merge with `talos merge experiment`. Choose `--ff-only`, `--no-ff` or `--squash`. Squash stages a single-parent result for a later commit. For OpenFOAM `polyMesh` directories, inspect paused proposals with `talos merge --preview`, approve validated candidates with `talos merge --accept-auto --candidate <ID>`, resolve regions with `talos resolve <polyMesh-dir> --region <ID> --ours|--theirs|--base`, or select an entire side with `--whole-mesh`. Resolve ordinary files with `talos resolve PATH --ours`, `--theirs` or `--manual` after editing text, then use `talos merge --continue` or `talos merge --abort`.
- Use `talos resolve <polyMesh-dir> --manual` for an in-place replacement, or `--from-dir <directory>` to import a complete mesh. Review the replacement before accepting. If you change a generation input, inspect the updated review and supply a fresh result.
- Use `talos revert REV` to apply the inverse change or `talos cherry-pick REV` to replay it. Cherry-pick accepts a linear `A..B` range. Add `--no-commit` to leave changes staged. Select a merge parent with `-m 1` or `-m 2`.
- Use `talos commit --amend` to edit the message in `core.editor`, `--no-edit` to keep it, or `-m "new message"`. Earlier revisions remain immutable. Revalidate changed engineering inputs.
- Use `talos rebase main`, `talos rebase --onto main old-base experiment` or `talos rebase -i HEAD~5` for linear ranges. Reorder the lines and use each revision once. Choose pick, reword, edit, squash, fixup or drop. For reword, edit the message on that line. For edit, amend or record additional commits before continuing. Use `talos rebase --rebase-merges main` to preserve merges in the checked-out branch.
- Resume replay with the original command and `--continue`, use `--skip` for a conflicted commit, or restore the starting history with `--abort`.

### Branches and releases

```bash
talos switch -c experiment
talos branch -m experiment aero-study
talos push -u origin aero-study
talos branch -vv
talos fetch origin --lazy
talos pull --merge
talos tag -a baseline-2026 -m "Validated baseline"
talos push origin --tags
```

List branches with `-a` or remote branches with `-r`. Set tracking with `talos branch --set-upstream-to origin/aero-study`, or remove it with `--unset-upstream`. Use `branch -d NAME` for merged branches or `-D` for intentional abandonment. The active branch cannot be deleted.

Use `talos fetch --check-tip origin main --json` for a single [branch tip comparison](/handbook/interchange/#checking-a-branch-tip) without transferring or verifying data. This leaves tracking refs unchanged.

Use `talos fetch [REMOTE] [BRANCH]`, `fetch --all` or `fetch --prune` to update tracking refs without checkout. For a deliberate history replacement use `talos push --force-with-lease origin experiment` or `--force-with-lease=experiment:FULL_ID`. The destination must still match. Protected branches reject rewrites.

For HTTPS, [`TALOS_TRANSFER_MODE`](/reference/configuration/#hosted-https-transfers) defaults to `auto`, which batches transfers on compatible servers. Use `legacy` to skip negotiation or `batch` to require support. See [transfer performance](/handbook/transfer-performance/) for timing comparisons and a two-clone test.

List live tags with `talos tag --list`, create a lightweight tag with `talos tag v1.0.0 [REV]`, and remove a local name with `talos tag -d NAME`. Fetch tags with `talos fetch origin --tags`. Publication refuses replacement of a different existing tag.

## Repository integrity and interchange

| Command | Purpose |
| --- | --- |
| `talos fsck [--repo PATH] [--json]` | Check refs, objects, layouts and chunks without modifying the repository. It reports what is present now and does not sync files to disk |
| `talos git import SOURCE DEST` / `talos git export DEST` | Convert complete local Git history, preserve safe symlinks and report mappings and losses |
| `talos clone SOURCE [DEST] [--depth N] [--filter blob:none]` | Select history on filesystem, SSH or [opted-in hosted remotes](/handbook/interchange/#hosted-transfers); omit both flags for a full clone |
| `talos fetch --deepen N` / `talos fetch --unshallow` | Extend or complete the recorded history without changing snapshot IDs |
| `talos archive REV OUTPUT` / `talos bundle create\|verify\|restore` | Export historical files or move a verifiable release offline |
| `talos signature sign\|verify\|trust\|untrust` | Sign snapshot or tag IDs and verify them against local trust |
| `talos extension approve\|revoke` | Manage local validators and merge drivers |
| `talos submodule pin\|list\|restore` | Record and materialize exact nested component versions |
| `talos patch export BASE TARGET OUTPUT` / `talos patch apply PATCH` | Exchange and apply text changes with exact preimage checks |

See [Moving and verifying releases](/handbook/interchange/) for examples, compatibility limits, and SSH setup.

## Mesh inspection

| Command | Purpose |
| --- | --- |
| `talos inspect <path> [--rev REV] [--json]` | Read format evidence, units, references and warnings from a committed file. Defaults to `HEAD`. |
| `talos mesh inspect TARGET` | Show stored codec details for a workspace path or content hash |
| `talos mesh verify TARGET` | Decode a stored mesh by path or content hash and verify its content hash |
| `talos mesh canonicalize <in_stl> <out_stl>` | Write a canonicalized STL representation |
| `talos mesh preview TARGET [--out FILE]` | Decode an STL or UGRID boundary preview; optionally write it as JSON |
| `talos mesh bench [in_stl]` | Compare `mesh-cells-v1` and `raw-cdc` on a binary STL or the built-in sample |

`add`, `checkout`, `hydrate` and `mesh verify` accept `--gpu` / `--no-gpu`. See [Models and formats](/modelling/models-and-formats/) and the codec chapters in the [Engineering handbook](/handbook/).

## Pipelines, solvers and provenance

| Command | Purpose |
| --- | --- |
| `talos run [--profile NAME] [--commit "message"]` | Execute the `talos.yaml` pipeline |
| `talos bisect start\|run\|status\|reset` | Find a first failing snapshot with a bounded simulation or command probe; see the [Workspace and history guide](/handbook/workspace-history/) |
| `talos lineage <artifact_or_hash>` | Trace provenance backward and forward through derivations |
| `talos circuits` | List the lap simulator's F1 and Formula Student circuits. Needs the `lapsim` extra |
| `talos report <base> <head> [--format NAME]` | Generate an engineering report. `--fsae-design` and `--html` need the `aero` extra |
| `talos audit verify` | Recompute the audit ledger hash chain |
| `talos audit summary` | Inspect compute attribution and event totals |

`run` and `report` need the `ci` extra. Workers come from [plugins](/start/installation/#simulation-plugins). If a stage's worker is not installed, `run` stops before the first stage and names the component to add.

`run` options include `--actor human|ci|agent` for attribution and `--max-atr <units>` to override the run compute budget for one invocation.

```bash
talos run --profile fast --commit "Baseline rear wing"
talos lineage build/lap_results.json
talos report main feat/high-df --fsae-design --html --out pack.html
talos audit verify
```

## Remotes, Workbench and workers

| Command | Purpose |
| --- | --- |
| `talos remote add\|list\|remove\|refs` | Manage filesystem, OpenSSH, S3-compatible or Talos HTTP remotes; `refs` lists filesystem and SSH refs |
| `talos push` / `talos pull` / `talos clone` | Exchange reachable objects, chunks and refs |
| `talos login` / `talos logout` / `talos whoami` | Manage saved server tokens and commit identity |
| `talos ui [--open]` | Launch the local Workbench |
| `talos serve --data <dir>` | Host multiple projects with the server API |
| `talos worker start [--server URL] [--executor docker\|slurm\|local]` | Run a remote compute worker. Supply the server with `--server` or `TALOS_SERVER_URL` |
| `talos server user add <name>` | Create a hosted server user |

Workbench, `serve`, `export-demo` and host user management require the `server` extra. `worker start` requires `ci` and the plugins its jobs use. See [Distributed compute](/modelling/distributed-compute/) and [Workbench & API](/development/workbench-and-api/).

## AI agents

| Command | Purpose |
| --- | --- |
| `talos mcp serve [--transport stdio\|http] [--repo PATH]` | Start the Model Context Protocol server for a local repository (defaults to the current directory) |
| `talos mcp serve --server-repo URL [--server-ref REV]` | Start the stdio MCP server for an authenticated hosted project |

The MCP server requires the `mcp` extra. See [Plugins and MCP](/development/plugins-and-mcp/) and [Audit & agents](/handbook/audit/).
