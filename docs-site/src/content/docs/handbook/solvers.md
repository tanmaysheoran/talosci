---
title: CFD & LapSim
description: How geometry, fast aero, OpenFOAM, aero maps and the Rust lap simulator connect a design change to lap time.
sidebar:
  order: 13
---

Suppose a steeper flap produces more downforce and more drag. The engineering question is whether the car gains more time in corners than it loses on straights. A workflow connects the geometry to that decision.

The solvers are plugins, separate from the storage engine and pipeline runner. The motorsport plugin provides geometry, fast aero and the aero map. The OpenFOAM and lap simulation plugins provide the rest. TalosCI caches and records any worker's results the same way.

**Geometry** — Build the wing from parameters, inspect the mesh and check configured limits such as keep-out boxes, ground clearance and frontal area.

**Fast aero** — NeuralFoil estimates two-dimensional airfoil behavior. The worker applies finite-wing and other engineering corrections to estimate lift and drag. This is useful for screening candidate designs.

**CFD** — The OpenFOAM 2406 path prepares a case, meshes with snappyHexMesh and runs simpleFoam with a turbulence model. MPI can distribute solver work. Residuals help assess convergence, while force histories and surface fields explain the result.

**Aero map** — Organize aerodynamic results into a form the vehicle model can query. The map links the aero calculation to lap simulation.

**LapSim** — The Rust quasi-steady solver uses track curvature and available tire forces to limit corner speed. A forward pass limits acceleration, a backward pass accounts for braking, and integrating time over distance gives the lap. The trace includes speed, G loads, drag, downforce and controls.

![Synchronized laps on the same track with speed, time delta and acceleration traces](/media/shot-replay.jpg)

LapSim can also run independently with built-in circuits or imported XY, GPS, GPX and compatible CSV data. Compare two traces at the same track distance to see where one design gains time.

## Where does the solver run?

A local workstation can run the pipeline. A hosted Workbench can dispatch jobs to connected remote workers. A Docker executor runs containerized work, while a Slurm executor submits to a cluster with its own scheduler and runtime. Storage plugins can use CUDA or Vulkan on the host encoding files. Turning on GPU storage does not change the CFD solver.

<span class="source-note">python/talos_ci/{plugins,worker_agent}.py · talosci-motorsports: python/talos_motorsport/ · talosci-openfoam: python/talos_openfoam/ · talosci-lapsim: crates/talos-lapsim/src/solver.rs</span>
