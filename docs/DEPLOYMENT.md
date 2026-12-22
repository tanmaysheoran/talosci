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
