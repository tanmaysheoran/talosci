---
title: Distributed compute
description: Host the Workbench on a small server and run OpenFOAM on lab workstations or Slurm clusters through outbound HTTPS workers, with notes on Docker security and where GPUs matter.
sidebar:
  order: 6
---

CFD rarely runs on the machine that hosts the team's web interface. In TalosCI, the Workbench server holds projects and queues jobs. Workers on a lab workstation or a cluster login node connect out to the server over HTTPS, take jobs, run them and send the results back. Workers need no inbound firewall ports.

## How a remote job runs

1. The server queues a run for workers. In `remote` mode it queues every run. In `hybrid` mode it queues a run that needs OpenFOAM when the server cannot run Docker itself and a Docker or Slurm worker is online.
2. A worker registers, polls, and leases the job.
3. The worker pulls the target snapshot into a persistent local cache, then copies it into a scratch workspace.
4. It runs the pipeline with its executor, Docker or Slurm, streaming logs, residuals and force histories to the Workbench. A heartbeat every two seconds keeps the lease alive and delivers cancellation requests. Cancelling stops the container or runs `scancel`.
5. If the run commits to a branch, the worker pushes the new snapshot back to the server.

## 1. Serve the Workbench in remote or hybrid mode

Install `server` and the plugins your pipelines use, such as `openfoam`. The server checks every stage's worker before it queues a run, so it needs the plugins even when it never solves anything itself.

```bash
export TALOS_WORKER_SECRET="$(openssl rand -hex 24)"
talos serve --data ./talos-data --accounts \
  --worker-mode hybrid --worker-secret "$TALOS_WORKER_SECRET"
```

`--worker-mode` (or `TALOS_WORKER_MODE`) controls where heavy runs go:

- `hybrid` (default) runs OpenFOAM on the server's Docker when it is enabled and available. Otherwise, it sends the job to a connected Docker or Slurm worker.
- `remote` sends runs to workers.
- `local` keeps runs on the server.

`talos serve` binds to `127.0.0.1:8080` by default. Workers on other networks need an HTTPS address. The production stack in `deploy/compose.prod.yaml` adds Caddy TLS, accounts and single sign-on; the repository's `docs/DEPLOYMENT.md` walks through it.

For Compose, [build the plugin packages](/development/local-setup/#build-the-plugins) first. Set `TALOS_PLUGINS=openfoam` for CFD alone or `TALOS_PLUGINS=motorsport` for the rear-wing workflow when you build the image. Rebuild the image after changing the selection or updating a package.

## 2. Prepare a worker host

Install Talos on the worker with every plugin the pipeline uses: `openfoam` for CFD alone, or `motorsport` for the rear-wing example. Keep plugin versions the same as on the server. Then authenticate it twice:

- The **worker secret** (`--worker-secret` or `TALOS_WORKER_SECRET`) lets it register and poll for jobs.
- A **user token** lets it pull snapshots and push results. Run `talos login https://talos.yourteam.edu` on the worker host, or pass `--token` or `TALOS_TOKEN`. Without a token, a job fails with `Run talos login … first`.

For a Docker worker, install Docker and pre-pull the image. For a Slurm worker, the login node needs `sbatch`, `squeue` and `sacct`, plus a container runtime or OpenFOAM in the environment.

```bash
docker pull opencfd/openfoam-default:2406
```

## 3. Start workers

```bash
# Lab workstation with Docker OpenFOAM 2406
talos worker start \
  --server https://talos.yourteam.edu \
  --worker-secret "$TALOS_WORKER_SECRET" \
  --name lab-aero-box --executor docker --cpus 16 --memory-gb 64

# University Slurm cluster (login node with Apptainer / Singularity / module load)
talos worker start \
  --server https://talos.yourteam.edu \
  --worker-secret "$TALOS_WORKER_SECRET" \
  --name hpc-slurm --executor slurm \
  --slurm-partition aero --slurm-runtime apptainer --cpus 32 --memory-gb 128
```

Other options:

- `--cpus` and `--memory-gb` set what the worker advertises, the most a job's Docker containers may use, and the cap on MPI ranks.
- `--docker-image` sets the allowed image list. The default is `opencfd/openfoam-default:2406`.
- `--cache-dir` moves the persistent cache from its default, `~/.cache/talos-worker`.
- `--slurm-account` sets the billing account.
- `--slurm-runtime` accepts `apptainer` (default), `singularity`, `docker` or `native`.
- `--once` runs at most one job and exits, which is useful for testing or for a scheduler-managed worker.

### Slurm specifics

Each OpenFOAM step, meshing and then solving, is a separate `sbatch` job. It requests `--cpus-per-task` and `--mem` from the stage's `cpus` and `memory_gb` parameters, adds the partition and account if set, and has a one-hour time limit. With Apptainer or Singularity, Talos runs the image as `docker://opencfd/openfoam-default:2406` unless the stage's `docker_image` names a `.sif` file or another URI. With `native`, it runs the OpenFOAM commands directly. The OpenFOAM environment must then already be available to the batch job, for example loaded with `module load` in the shell that starts the worker.

The case directory is created under the worker's cache directory, and the batch script changes into it on the compute node. Put `--cache-dir` on a filesystem that compute nodes can see. MPI ranks run inside a single task's CPU allocation, so one solve uses one node.

The scheduler enforces resource limits on Slurm. The worker's direct Docker resource caps do not apply there. The Slurm Docker command disables networking; for Apptainer, Singularity or native execution, configure network isolation on the cluster.

## Security: Docker on the server

```bash
talos serve --data ./talos-data --accounts --allow-docker-workers
```

:::danger
`--allow-docker-workers` (or `TALOS_ALLOW_DOCKER_WORKERS`, or `deploy/compose.docker-workers.yaml`) lets the server start containers on its own Docker daemon. Docker daemon access is effectively administrative access to that host. Enable it only on trusted team servers. Otherwise, run CFD on isolated remote workers.
:::

The direct Docker runner starts containers without network access, with all Linux capabilities dropped, with `no-new-privileges` and a process limit, and under the UID and GID of the Talos process. CPU and memory are capped, and the image must be on the allow list. On the server, each container is limited to 4 CPUs, 8 GB and 60 minutes by default. Larger cases belong on a worker that advertises more resources.

## Storage GPU versus solver compute

Two separate kinds of computation happen here:

- **Storage codecs.** With `compute.gpu` enabled, Talos can use CUDA on the machine running Talos for UGRID transforms, OpenFOAM point searches and decoding, quad matching and topology reconstruction. On a worker, that speeds up adding or checking out large meshes. See [CPU & CUDA](/handbook/compute/) and the [DrivAer benchmark](/handbook/benchmark/).
- **The CFD solver.** The OpenFOAM worker runs `snappyHexMesh` and `simpleFoam` on CPUs, in parallel through MPI when `n_procs` is greater than 1. The GPU setting does not change the solver. Solver throughput depends on the cores and memory you give the worker and job.

Enabling GPU storage on the Workbench host does not make CFD faster.

## Troubleshooting

- **Run CFD button disabled with a Docker reason:** the server has Docker disabled or unavailable, and no Docker or Slurm worker is online. Start a worker. In `remote` mode the button stays enabled, and jobs wait in the queue until a worker connects.
- **`Worker authentication required`:** the worker secret does not match the server's, and no valid user token was supplied.
- **`Docker image … is not in the server allowlist`:** the stage's `docker_image` is not among the server's `--docker-image` values or the worker's.
- **`Slurm 'sbatch' binary not found on PATH`:** start the Slurm worker on a login node, or in an environment where Slurm is loaded.

## Related

- [CFD workflow](/modelling/cfd-workflow/)
- [CFD & LapSim](/handbook/solvers/)
- [CPU & CUDA](/handbook/compute/)
- [CLI reference](/reference/cli/)
