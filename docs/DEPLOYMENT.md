# Deploying TalosCI for a Motorsport / Formula Student Team

This guide covers running TalosCI in production with HTTPS (Caddy), SSO (OIDC / GitHub), remote compute workers (university lab workstation or Slurm HPC cluster), and automated backups.

## 1. Quick Start — Hosted Server with Automatic HTTPS

Run these commands from the `talosci` checkout. The default image contains the host alone. For a rear-wing project, place the three [plugin checkouts](../README.md#3-build-the-simulation-plugins) beside it and build their packages first:

```bash
bash scripts/build-plugins.sh
export TALOS_PLUGINS=motorsport
export TALOS_DOMAIN=talos.yourteam.edu
export TALOS_ACCOUNTS=true
export TALOS_WORKER_MODE=hybrid
export TALOS_WORKER_SECRET="$(openssl rand -hex 24)"

docker compose -f deploy/compose.prod.yaml up --build -d
```

For CFD alone, use `bash scripts/build-plugins.sh --only openfoam` and `TALOS_PLUGINS=openfoam`. For a plugin-free server, skip the package build and leave `TALOS_PLUGINS` unset. Compose passes this setting at build time. The image builder selects package filenames from `uv.lock`. Rebuild the image when the package selection or contents change. Installing a plugin leaves Docker execution disabled on the server by default.

Create the initial admin account (or let the first SSO login provision the initial admin):

```bash
docker compose -f deploy/compose.prod.yaml exec talos talos server user add lead --admin --data /data
```

### Testing hosted batch transfers

The built-in HTTPS client negotiates batching by default. Account servers advertise batch checks, reads and writes when the native bindings support them. Older clients can still use the original endpoints. After upgrading, check `capabilities` and `batch_v1` in the authenticated `GET /v1/repos/{repo}` response.

Use the [handbook comparison](https://docs.talosci.com/handbook/transfer-performance/#compare-modes-on-a-test-server) to test full clones on a disposable project. Measure the operations your team uses separately. In the [loopback HTTPS tests](https://talosci.com/research/transfer-performance/), the one-file push needed fewer requests. Fetching that edit took longer in four pairs, but [longer runs](../research/benchmarks/hosted_pairs/README.md#small-fetches) found little difference.

Set `TALOS_TRANSFER_CAPABILITIES` in the **server** environment to replace the default list. Restart the server after changing the value. Both Compose files pass through this variable. Recreate the service to apply a new environment.

| Server value | Available operations |
| --- | --- |
| Unset (default) | `batch-probe-v1,batch-read-v1,batch-write-v1` for ordinary hosted transfers |
| Empty string | Disable all batch routes and retain legacy sync |
| `batch-probe-v1,batch-read-v1` | Batch downloads with legacy uploads for clients in auto mode |

To offer shallow and filtered history, add `subset-v1` explicitly. It requires both probe and read support. This example retains all three defaults and adds subsets.

```sh
export TALOS_TRANSFER_CAPABILITIES=batch-probe-v1,batch-read-v1,batch-write-v1,subset-v1
```

These switches affect every project on the deployment. Missing native methods suppress the dependent capabilities. Local and standalone Workbench instances never mount the routes. The adapter uses `POST /v1/repos/{repo}/transfer/{probe,read,write}` on the existing origin and connection pool. Existing role and session checks apply. The server still verifies the inventory and enforces branch policy, leases and path locks at publication.

Set `TALOS_TRANSFER_MODE` in the **client** process:

| Value | Built-in hosted behavior |
| --- | --- |
| `auto` (default) | Negotiate per operation. Use legacy sync if required capabilities are absent before transfer. An explicit subset request always requires subset support. |
| `legacy` | Use the original sync requests. Hosted subset operations are unavailable. |
| `batch` | Require the capabilities for the requested direction. Use this for measurements to detect unsupported servers. |

Uploads require probe, read and write because an existing encoding may reference different chunks. Fetch and clone require probe and read. Ref and tag updates stay on their original endpoints. Tag downloads use the original graph walk. A legal individual blob can require its own request when framing would exceed the page limit.

Allow identity encoding, streamed requests and responses, up to 256 KiB of control JSON and up to 64 MiB per framed body. Each process admits up to eight pages and 128 MiB of reserved page data, with up to two pages and one upload per repository. A page larger than the normal 32 MiB repository allowance reserves that repository's payload budget exclusively. Budget additional memory for Python, TLS, native verification, serialization and proxy buffers. Set proxy timeouts to allow repository confirmation. A 429 means the service is busy.

A failed write may leave an immutable prefix. Reconcile using a new push after checking the failure. For an uncertain branch or tag update, the client reports a fresh observation if it can read one. That observation cannot identify the writer. Fetch and check tracking and audit history before any new push. A competing tracking update after confirmed publication also requires reconciliation. Never replay publication automatically.

For rollback, stop starting new subset clones. Keep probe, read and `subset-v1` available for existing partial clients until they have completed `fetch --unshallow` and hydrated the desired files. Let active operations finish or cancel them. Switch clients that require `batch` to `auto` or `legacy`. Set `TALOS_TRANSFER_CAPABILITIES=""` and restart the service. Unsetting the variable restores the three default capabilities. Preserve the old routes, promises, recovery receipts and stored data.

#### Server experiments

Use one disposable project on a separate server. Each setting affects the entire server process. Start with both variables unset. Install matching Python and native builds. Change exactly one value, restart and compare the same workload. Then test both together.

| Setting | Scope | What to verify |
| --- | --- | --- |
| `TALOS_GROUP_INSTALL=1` | Chunk pages on `batch-write-v1`. Up to 64 frames and 16 MiB of payload per group. Larger individual frames follow the existing single-key path. | A successful response covers the entire page. On failure, some keys can already be visible. Reconcile presence and retry the push after resolving the error. |
| `TALOS_PUBLICATION_PREFLIGHT=0` | Hosted branch and tag updates, including pushes from legacy clients. Restores an extra read of every stored file before the final check. By default the server reads each file once, during the final check. | Both values check historical paths, confirm all selected data, enforce branch policy and check path locks, including mode changes. |

Both modes require matching server and native builds. Before changing a hosted branch or tag, the server confirms the complete graph under the repository write lock, including inherited and lazy content. It indexes the new snapshots only after that check passes. A lock acquired during a push can still block the branch update.

A branch or tag can be published before its reference receipt is delivered. If delivery fails, HTTP 500 reports pending audit recovery. Resolve the storage problem and reopen the repository so it can finish the queued receipt. A branch update can also succeed before the server records the push or notifies listeners. The audit log may contain the reference update without the separate push receipt. Fetch and check the current reference and audit history before pushing again.

Neither switch advertises a capability. To roll back, drain active writes, unset the variables and restart. Keep the repository, recovery records, locks and promises. For an uncertain reference update, inspect the remote tip and audit history before starting another operation. Rolling back subset service requires the separate completion steps above.

## 2. Single Sign-On (OIDC & GitHub OAuth2)

Set either or both sets of environment variables before launching `deploy/compose.prod.yaml`:

- **Generic OIDC (Google, Keycloak, university Microsoft Entra ID / Azure AD)**:
  - `TALOS_OIDC_ISSUER` (e.g. `https://accounts.google.com` or `https://login.microsoftonline.com/<tenant>/v2.0`)
  - `TALOS_OIDC_CLIENT_ID`
  - `TALOS_OIDC_CLIENT_SECRET`
  - `TALOS_OIDC_DISPLAY_NAME` (e.g. `SRM SSO`)
  - Callback URL to register with your IdP: `https://<TALOS_DOMAIN>/api/auth/oidc/callback`
- **GitHub OAuth2**:
  - `TALOS_GITHUB_CLIENT_ID`
  - `TALOS_GITHUB_CLIENT_SECRET`
  - Callback URL to register on GitHub: `https://<TALOS_DOMAIN>/api/auth/github/callback`

## 3. Connecting Remote Lab / HPC Compute Workers

The server resolves pipeline workers before queueing a job, even in `remote` mode. Install the same plugins on the server and each worker. Copy the trusted packages from `wheels/` into the matching TalosCI checkout on each worker, then run:

```bash
uv sync --locked --no-dev --extra motorsport
source .venv/bin/activate
talos login https://talos.yourteam.edu
```

Use `--extra openfoam` for CFD alone. Set `TALOS_WORKER_SECRET` to the server's value on the worker host through your secret manager. Registration uses that secret. Snapshot transfers use the account from `talos login` or a `TALOS_TOKEN` with access to the project. See [Distributed compute](../docs-site/src/content/docs/modelling/distributed-compute.md) for executor requirements.

### Lab Workstation (Docker OpenFOAM)

```bash
docker pull opencfd/openfoam-default:2406
talos worker start \
  --server https://talos.yourteam.edu \
  --worker-secret "$TALOS_WORKER_SECRET" \
  --name lab-aero-box \
  --executor docker \
  --cpus 16 --memory-gb 64
```

### University HPC Cluster (Slurm + Apptainer)

```bash
talos worker start \
  --server https://talos.yourteam.edu \
  --worker-secret "$TALOS_WORKER_SECRET" \
  --name hpc-slurm-login \
  --executor slurm \
  --slurm-partition aero \
  --slurm-account fsae2026 \
  --slurm-runtime apptainer \
  --cpus 32 --memory-gb 128
```

## 4. Storage Maintenance & Atomic Backups

- **Garbage collection & log pruning**: Open **Project → Settings → Storage & Garbage Collection** (or call `POST /api/repos/{repo}/gc`). GC automatically preserves snapshots referenced by open Pull Requests and active runs.
- **Automated backups**: Run `./scripts/backup-talos.sh /srv/talos/data /srv/backups/talos` via cron (uses SQLite's online `.backup` API for WAL safety while excluding regenerable `cad-cache` and scratch `work/` directories).

## 5. Upgrading Storage Writers

A commit, push or merge that reports success on Linux has synced its files and directories to disk first. [When is a write saved?](../docs-site/src/content/docs/handbook/store.md) explains the promise and its limits. It applies to the software that writes to the disk, so an older server or SSH host does not gain it from an upgraded client.

1. List every program that writes to the storage: command line and Python installs, workers, hosted servers, SSH hosts, linked workspaces and machines that share a mounted remote.
2. Back up with `./scripts/backup-talos.sh`. Restore the archive into a separate folder and run `talos fsck` there.
3. Stop the older writers. Save the output of `talos fsck --json` and the current branch targets.
4. Shut the server down cleanly and start it again before relying on files written by older versions. The upgrade does not repair missing data.
5. Upgrade the machines that own the storage first, then every other writer. Older readers keep working.
6. Try a disposable project on the production disk. Add a file, commit, push twice, create a tag, fetch into a new folder and compare the restored files.
7. Move the remaining projects once error rates and write times look normal.

There is no format change, so an older version can still read the data. Writes made by an older version lack the promise again.

### When a storage write fails

The server returns status 500 with a reference. Search the server log for that reference to find the failed step and path. Workbench and API clients never receive the path.

| What you see | What to do first | Before writing again |
|---|---|---|
| Directory sync is unsupported | Check the filesystem type and mount options | Move the project to storage that supports directory sync |
| Disk full or quota reached | Stop retries and free space outside the project | Retry the same command |
| Permission denied or read-only | Check the folder's owner and mount state | Correct the setting, then retry |
| Input/output error | Stop all writers and keep the logs | Check the disk, or restore onto healthy storage |
| Push or merge outcome unknown | Read the branch target on the remote | Repeat only if the branch has not moved to your commit |
| A remote reference is locked | Find the program that holds the lock | Remove the lock only after that program has ended |
| `talos fsck` reports missing data | Copy the project before changing it | Restore from a remote or backup and check again |

Leave stored files in place after a failure. A retry checks them again and syncs them before it uses them. Opening a project can finish an interrupted operation, so copy the folder first when you need the original state for an investigation.
