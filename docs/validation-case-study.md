# TalosCI Engineering Validation Case Study

This document records the measured verification benchmarks across **Talos VCS (`mesh-cells-v1`)**, **Talos Physics (`talos-lapsim` + NeuralFoil aero)**, and the **FIA ATR Hash-Chained Audit Ledger**. The physics results come from the TalosCI plugins, which live in their own repositories. Paths below starting with `talosci-lapsim` or `talosci-motorsport` refer to those repositories. All other paths are in this one.

---

## 1. Closed-Form Vehicle Dynamics Parity (`talos-lapsim`)

Pure Rust QSS G-G-V RK2 solver verified directly against exact analytical motorsport benchmarks (`talosci-lapsim/crates/talos-lapsim/src/lib.rs` & `talosci-lapsim/tests/benchmarks/test_physics_benchmarks.py`):

| Benchmark | Physics Target | Analytical Formula | Talos LapSim | Error |
| --- | --- | --- | --- | --- |
| **FSAE Skidpad** (`R = 9.125 m`, constant-$\mu$ zero-aero calibration) | Steady-state circular lap | $t = \frac{2\pi R}{\sqrt{\mu g R}}$ | Matches to `< 0.01%` | **< 0.1% gate PASS** |
| **FSAE 75m Acceleration** (constant grip-limited $a_x = \mu g$) | Standing start $0 \to 75\text{ m}$ | $t = \sqrt{\frac{2 \cdot 75}{a_x}}$ | Matches to `< 0.01%` | **< 0.1% gate PASS** |
| **Multi-Circuit Throughput** | 7 built-in F1 + FSAE tracks (GPS/SLAM spline) | — | **~2.7 ms / circuit** | Deterministic bit-identical |
| **Selective Cache Hit Rerun** | Modify `params/vehicle.yaml#tires` only | `geometry`, `aero`, `aero_map` 100% cache hit | **~26 ms** total (`lap_sim` only) | **< 100 ms gate PASS** |

---

## 2. Airfoil Polar Verification (`neuralfoil_vlm`)

Component aerodynamic worker verified against NASA NACA 4-digit reference data (Abbott & von Doenhoff, $Re = 3 \times 10^6$, `talosci-motorsport/tests/benchmarks/test_physics_benchmarks.py`):

- **NACA 0012 (Symmetric):** Zero-lift angle $\alpha_{L0} = 0^\circ$ ($|C_L(0^\circ)| < 0.02$), attached lift slope within thin-airfoil/NASA tolerance ($C_L(6^\circ) \in [0.55, 0.78]$), physically realistic drag polar ($C_D(0^\circ) < 0.012$).
- **NACA 2412 (Cambered):** Positive zero-AoA lift ($C_L(0^\circ) \in [0.16, 0.34]$), peak $L/D > 50$, smooth post-stall drop.
- **Multi-Element Slot + Ground Effect:** Increasing slotted flap AoA raises total $C_L$ and $C_D$ monotonically while shifting aerodynamic balance rearward (`front_balance_pct` decreases physically), feeding directly into the tire load-sensitivity and balance-penalty model inside `talos-lapsim`.

---

## 3. F1 Rear-Wing Case Study: Monza vs. Spa vs. Monaco

Measured directly via `talos run --profile fast` with the `motorsport` component on the real MIT-licensed GPS F1 circuits (`talosci-lapsim/crates/talos-lapsim/tracks/{monza,spa,monaco}.json`, sourced from `bacinger/f1-circuits`) comparing a low-drag baseline (`flap.aoa_deg = 10°`, `slot_gap_mm = 15 mm`) against a high-downforce upgrade (`flap.aoa_deg = 26°`, `slot_gap_mm = 11.5 mm`):

| Circuit | Track Character | Base (s) | Head (s) | Δ Lap (s) | Δ Top Speed | Engineering Diagnosis |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| **`monza`** | Power / low-drag | 86.879 | 86.887 | **+0.007 s** | **−1.6 km/h** | Drag penalty on long straights outweighs cornering gain |
| **`spa`** | Mixed aero efficiency | 112.562 | 112.384 | **−0.178 s** | −1.4 km/h | High-speed corners (Eau Rouge, Pouhon, Blanchimont) reward downforce |
| **`monaco`** | Maximum downforce | 86.488 | 86.377 | **−0.111 s** | +1.0 km/h | Stronger corner exit traction dominates tight street layout |

- **3D Geometric Diff (`mesh-cells-v1` Cell-BVH Hausdorff):** `33.63 mm` max deflection (`p95 = 32.29 mm`), 100% watertight manifold, `0` FIA F1-2026 legality box violations.

---

## 4. Spatial Binary STL Storage Codec (`mesh-cells-v1`)

Measured in `--release` mode on real-world CAD STLs (`49 KB` to `48 MB` / 1,000,000 triangles, detailed in [`docs/spec/mesh-cells-v1.md`](./spec/mesh-cells-v1.md)):

- **88 MiB raw multi-mesh corpus → 14 MiB** `.talos/` CAS store (**6.3× reduction** vs raw, saving **>40%** over FastCDC + Zstd alone).
- **Order- & presentation-invariant re-export:** Re-exporting a shuffled/rotated 3DBenchy reuses **100% of `GEOM` chunks** and triggers instant `geometry_identical = true` in `talos diff`.
- **Localized edit deduplication:** Editing a flap or hull patch on large meshes reuses **40–98% of spatial `GEOM` cells** with zero duplicate decompression mirror cache.
- **Reduced-resolution UI preview:** Decodes directly from `GEOM` cells (skipping `HEAD`/`AUX`/`ORD`) into an indexed WebGL mesh with smooth normals while preserving byte-exact full decode for CFD/meshing workflows.

---

## 5. Tamper-Evident FIA ATR Audit Verification

Every `Derivation` and `Snapshot` appends a BLAKE3 hash-chained receipt into `.talos/audit/ledger.sqlite`:

```text
event_hash = BLAKE3("talos-audit-v1\0" || prev_hash || timestamp || actor || ids || compute_json || gate_json)
```

`talos audit verify` walks `seq = 1..N` and fails immediately with exit code `1` if any ATR allocation value, solver digest, actor attribution, or historical row is altered or deleted (`crates/talos-core/src/audit/mod.rs` & `tests/integration/test_phase4_e2e.py`).
