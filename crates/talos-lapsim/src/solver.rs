//! Deterministic Quasi-Steady-State (QSS) G-G-V forward/backward lap-time solver.

use serde::{Deserialize, Serialize};

use crate::track::{Result, Track};
use crate::vehicle::{AeroMap, VehicleParams};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TracePoint {
    pub distance_m: f64,
    pub x_m: f64,
    pub y_m: f64,
    pub speed_ms: f64,
    pub ax_g: f64,
    pub ay_g: f64,
    pub downforce_n: f64,
    pub drag_n: f64,
    pub throttle: f64,
    pub brake: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LapResult {
    pub circuit: String,
    pub category: String,
    pub track_length_m: f64,
    pub lap_time_s: f64,
    pub sector_times_s: Vec<f64>,
    pub top_speed_ms: f64,
    pub min_speed_ms: f64,
    pub avg_speed_ms: f64,
    pub max_lat_g: f64,
    pub max_accel_g: f64,
    pub max_brake_g: f64,
    pub trace: Vec<TracePoint>,
}

/// Solve the QSS G-G-V lap-time profile for `vehicle` + `aero` on `track`.
///
/// Pure deterministic floating-point computation (< 2 ms per circuit in release mode).
pub fn simulate_lap(track: &Track, vehicle: &VehicleParams, aero: &AeroMap) -> Result<LapResult> {
    vehicle.validate()?;
    let n = track.samples.len();

    // 1. Compute drag/power/gear-limited straight-line top speed v_max.
    let v_max = solve_top_speed(vehicle, aero);

    // 2. Compute maximum steady-state cornering speed v_lat(i) at every sample via bisection.
    let mut v_lat = vec![v_max; n];
    for i in 0..n {
        let s = track.samples[i];
        let abs_k = s.kappa_1_per_m.abs();
        if abs_k > 1e-8 {
            v_lat[i] = solve_corner_speed(abs_k, s.banking_rad, v_max, vehicle, aero);
        }
    }

    // 3. Forward integration (acceleration-limited along G-G-V envelope).
    let mut v_fwd = v_lat.clone();
    if track.standing_start {
        v_fwd[0] = 0.0;
        forward_pass(track, vehicle, aero, &v_lat, &mut v_fwd, 0);
    } else if track.closed_loop {
        // Start from the slowest apex so closed-loop wrap-around converges in 2 passes.
        let apex_idx = find_min_index(&v_lat);
        v_fwd[apex_idx] = v_lat[apex_idx];
        forward_pass_closed(track, vehicle, aero, &v_lat, &mut v_fwd, apex_idx);
        forward_pass_closed(track, vehicle, aero, &v_lat, &mut v_fwd, apex_idx);
        // Ensure terminal sample matches index 0 for closed loops.
        v_fwd[n - 1] = v_fwd[0];
    } else {
        forward_pass(track, vehicle, aero, &v_lat, &mut v_fwd, 0);
    }

    // 4. Backward integration (braking-limited along G-G-V envelope).
    let mut v_prof = v_fwd;
    if track.closed_loop && !track.standing_start {
        let apex_idx = find_min_index(&v_lat);
        backward_pass_closed(track, vehicle, aero, &mut v_prof, apex_idx);
        backward_pass_closed(track, vehicle, aero, &mut v_prof, apex_idx);
        v_prof[n - 1] = v_prof[0];
    } else {
        backward_pass_open(track, vehicle, aero, &mut v_prof);
    }

    // 5. Integrate exact lap & sector times and generate distance-aligned telemetry trace.
    let mut lap_time_s = 0.0f64;
    let mut sector_times_s = vec![0.0f64; track.sector_end_m.len()];
    let mut cur_sector = 0usize;

    let mut top_speed_ms = 0.0f64;
    let mut min_speed_ms = f64::INFINITY;
    let mut max_lat_g = 0.0f64;
    let mut max_accel_g = 0.0f64;
    let mut max_brake_g = 0.0f64;

    let mut trace = Vec::with_capacity(n);

    for i in 0..n {
        let s = track.samples[i];
        let v = v_prof[i];
        let ae = aero.eval(v, 0.0, vehicle.air_density_kg_m3);

        let ax_ms2 = if i + 1 < n {
            let ds = (track.samples[i + 1].s_m - s.s_m).max(1e-9);
            (v_prof[i + 1] * v_prof[i + 1] - v * v) / (2.0 * ds)
        } else if i > 0 {
            let ds = (s.s_m - track.samples[i - 1].s_m).max(1e-9);
            (v * v - v_prof[i - 1] * v_prof[i - 1]) / (2.0 * ds)
        } else {
            0.0
        };

        let ay_ms2 = v * v * s.kappa_1_per_m;
        let ax_g = ax_ms2 / vehicle.g_ms2;
        let ay_g = ay_ms2 / vehicle.g_ms2;

        // Estimate normalized throttle / brake pedal commands in [0, 1].
        let max_fwd = forward_accel(
            v,
            s.kappa_1_per_m.abs(),
            s.banking_rad,
            s.grade_rad,
            vehicle,
            aero,
        );
        let max_brk = brake_decel(
            v,
            s.kappa_1_per_m.abs(),
            s.banking_rad,
            s.grade_rad,
            vehicle,
            aero,
        );
        let (throttle, brake) = if ax_ms2 >= -0.05 {
            let t = if max_fwd > 0.05 {
                (ax_ms2 / max_fwd).clamp(0.0, 1.0)
            } else if v >= v_max * 0.995 {
                1.0
            } else {
                0.0
            };
            (t, 0.0)
        } else {
            let b = if max_brk > 0.05 {
                ((-ax_ms2) / max_brk).clamp(0.0, 1.0)
            } else {
                1.0
            };
            (0.0, b)
        };

        if v > top_speed_ms {
            top_speed_ms = v;
        }
        if v < min_speed_ms && !(track.standing_start && i == 0) {
            min_speed_ms = v;
        }
        if ay_g.abs() > max_lat_g {
            max_lat_g = ay_g.abs();
        }
        if ax_g > max_accel_g {
            max_accel_g = ax_g;
        }
        if -ax_g > max_brake_g {
            max_brake_g = -ax_g;
        }

        trace.push(TracePoint {
            distance_m: s.s_m,
            x_m: s.x_m,
            y_m: s.y_m,
            speed_ms: v,
            ax_g,
            ay_g,
            downforce_n: ae.downforce_n,
            drag_n: ae.drag_n,
            throttle,
            brake,
        });

        if i + 1 < n {
            let ds = track.samples[i + 1].s_m - s.s_m;
            let v_next = v_prof[i + 1];
            let v_avg = 0.5 * (v + v_next);
            let dt = if v_avg > 1e-6 {
                ds / v_avg
            } else {
                // Exact constant-accel fallback if starting from v=0
                let a0 = max_fwd.max(0.1);
                (2.0 * ds / a0).sqrt()
            };
            lap_time_s += dt;
            let mid_s = s.s_m + 0.5 * ds;
            while cur_sector + 1 < sector_times_s.len() && mid_s > track.sector_end_m[cur_sector] {
                cur_sector += 1;
            }
            sector_times_s[cur_sector] += dt;
        }
    }

    if !min_speed_ms.is_finite() {
        min_speed_ms = 0.0;
    }
    let avg_speed_ms = if lap_time_s > 0.0 {
        track.total_length_m / lap_time_s
    } else {
        0.0
    };

    Ok(LapResult {
        circuit: track.name.clone(),
        category: track.category.clone(),
        track_length_m: track.total_length_m,
        lap_time_s,
        sector_times_s,
        top_speed_ms,
        min_speed_ms,
        avg_speed_ms,
        max_lat_g,
        max_accel_g,
        max_brake_g,
        trace,
    })
}

fn solve_top_speed(vehicle: &VehicleParams, aero: &AeroMap) -> f64 {
    let mut lo = 1.0f64;
    let mut hi = vehicle.v_max_gear_ms;
    // Check if powertrain exceeds drag even at gear-limited v_max
    let ae_hi = aero.eval(hi, 0.0, vehicle.air_density_kg_m3);
    if vehicle.powertrain_force_n(hi) >= ae_hi.drag_n + vehicle.rolling_resistance_n(&ae_hi) {
        return hi;
    }
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        let ae = aero.eval(mid, 0.0, vehicle.air_density_kg_m3);
        let net = vehicle.powertrain_force_n(mid) - ae.drag_n - vehicle.rolling_resistance_n(&ae);
        if net >= 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

fn solve_corner_speed(
    abs_kappa: f64,
    banking_rad: f64,
    v_max: f64,
    vehicle: &VehicleParams,
    aero: &AeroMap,
) -> f64 {
    let check_ok = |v: f64| -> bool {
        let ae = aero.eval(v, 0.0, vehicle.air_density_kg_m3);
        let ay_cap = vehicle.max_lat_accel(v, &ae, banking_rad);
        v * v * abs_kappa <= ay_cap
    };
    if check_ok(v_max) {
        return v_max;
    }
    let mut lo = 0.5f64;
    let mut hi = v_max;
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if check_ok(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// Net forward acceleration (m/s^2) respecting tire G-G ellipse, powertrain, drag, rolling, and grade.
#[inline]
fn forward_accel(
    v: f64,
    abs_kappa: f64,
    banking_rad: f64,
    grade_rad: f64,
    vehicle: &VehicleParams,
    aero: &AeroMap,
) -> f64 {
    let ae = aero.eval(v, 0.0, vehicle.air_density_kg_m3);
    let ay_cap = vehicle.max_lat_accel(v, &ae, banking_rad).max(1e-6);
    let ay = v * v * abs_kappa;
    let lat_ratio = (ay / ay_cap).clamp(0.0, 1.0);
    let long_avail = (1.0 - lat_ratio * lat_ratio).max(0.0).sqrt();

    let f_tire = vehicle.mass_kg * vehicle.max_tire_drive_accel(&ae) * long_avail;
    let f_pow = vehicle.powertrain_force_n(v);
    let f_drive = f_tire.min(f_pow);
    let f_res = ae.drag_n
        + vehicle.rolling_resistance_n(&ae)
        + vehicle.mass_kg * vehicle.g_ms2 * grade_rad.sin();
    (f_drive - f_res) / vehicle.mass_kg
}

/// Positive braking deceleration magnitude (m/s^2) respecting G-G ellipse + aero drag & rolling help.
#[inline]
fn brake_decel(
    v: f64,
    abs_kappa: f64,
    banking_rad: f64,
    grade_rad: f64,
    vehicle: &VehicleParams,
    aero: &AeroMap,
) -> f64 {
    let ae = aero.eval(v, 0.0, vehicle.air_density_kg_m3);
    let ay_cap = vehicle.max_lat_accel(v, &ae, banking_rad).max(1e-6);
    let ay = v * v * abs_kappa;
    let lat_ratio = (ay / ay_cap).clamp(0.0, 1.0);
    let long_avail = (1.0 - lat_ratio * lat_ratio).max(0.0).sqrt();

    let a_tire = vehicle.max_tire_brake_accel(&ae) * long_avail;
    let a_res = (ae.drag_n + vehicle.rolling_resistance_n(&ae)) / vehicle.mass_kg
        + vehicle.g_ms2 * grade_rad.sin();
    (a_tire + a_res).max(0.1)
}

struct StepGeom {
    ds: f64,
    abs_k0: f64,
    abs_k1: f64,
    bank: f64,
    grade: f64,
}

#[inline]
fn rk2_forward_step(v0: f64, g: StepGeom, vehicle: &VehicleParams, aero: &AeroMap) -> f64 {
    let a0 = forward_accel(v0, g.abs_k0, g.bank, g.grade, vehicle, aero);
    let v_mid = (v0 * v0 + a0 * g.ds).max(0.0).sqrt();
    let k_mid = 0.5 * (g.abs_k0 + g.abs_k1);
    let a_mid = forward_accel(v_mid, k_mid, g.bank, g.grade, vehicle, aero);
    (v0 * v0 + 2.0 * a_mid * g.ds).max(0.0).sqrt()
}

#[inline]
fn rk2_backward_step(v1: f64, g: StepGeom, vehicle: &VehicleParams, aero: &AeroMap) -> f64 {
    let d1 = brake_decel(v1, g.abs_k1, g.bank, g.grade, vehicle, aero);
    let v_mid = (v1 * v1 + d1 * g.ds).max(0.0).sqrt();
    let k_mid = 0.5 * (g.abs_k0 + g.abs_k1);
    let d_mid = brake_decel(v_mid, k_mid, g.bank, g.grade, vehicle, aero);
    (v1 * v1 + 2.0 * d_mid * g.ds).max(0.0).sqrt()
}

fn forward_pass(
    track: &Track,
    vehicle: &VehicleParams,
    aero: &AeroMap,
    v_lat: &[f64],
    v_fwd: &mut [f64],
    start: usize,
) {
    let n = track.samples.len();
    for i in start..(n - 1) {
        let s0 = track.samples[i];
        let s1 = track.samples[i + 1];
        let g = StepGeom {
            ds: (s1.s_m - s0.s_m).max(0.0),
            abs_k0: s0.kappa_1_per_m.abs(),
            abs_k1: s1.kappa_1_per_m.abs(),
            bank: s0.banking_rad,
            grade: s0.grade_rad,
        };
        let v_next = rk2_forward_step(v_fwd[i], g, vehicle, aero);
        v_fwd[i + 1] = v_lat[i + 1].min(v_next);
    }
}

fn forward_pass_closed(
    track: &Track,
    vehicle: &VehicleParams,
    aero: &AeroMap,
    v_lat: &[f64],
    v_fwd: &mut [f64],
    start: usize,
) {
    let m = track.samples.len() - 1; // periodic index count [0..m)
    for step in 0..m {
        let i = (start + step) % m;
        let next = (i + 1) % m;
        let s0 = track.samples[i];
        let s1 = track.samples[i + 1];
        let g = StepGeom {
            ds: (s1.s_m - s0.s_m).max(0.0),
            abs_k0: s0.kappa_1_per_m.abs(),
            abs_k1: s1.kappa_1_per_m.abs(),
            bank: s0.banking_rad,
            grade: s0.grade_rad,
        };
        let v_next = rk2_forward_step(v_fwd[i], g, vehicle, aero);
        v_fwd[next] = v_lat[next].min(v_next);
    }
}

fn backward_pass_open(track: &Track, vehicle: &VehicleParams, aero: &AeroMap, v_prof: &mut [f64]) {
    let n = track.samples.len();
    for i in (0..(n - 1)).rev() {
        let s0 = track.samples[i];
        let s1 = track.samples[i + 1];
        let g = StepGeom {
            ds: (s1.s_m - s0.s_m).max(0.0),
            abs_k0: s0.kappa_1_per_m.abs(),
            abs_k1: s1.kappa_1_per_m.abs(),
            bank: s0.banking_rad,
            grade: s0.grade_rad,
        };
        let v_prev = rk2_backward_step(v_prof[i + 1], g, vehicle, aero);
        if v_prev < v_prof[i] {
            v_prof[i] = v_prev;
        }
    }
}

fn backward_pass_closed(
    track: &Track,
    vehicle: &VehicleParams,
    aero: &AeroMap,
    v_prof: &mut [f64],
    start: usize,
) {
    let m = track.samples.len() - 1;
    for step in 0..m {
        let next = (start + m - step) % m;
        let i = (next + m - 1) % m;
        let s0 = track.samples[i];
        let s1 = track.samples[i + 1];
        let g = StepGeom {
            ds: (s1.s_m - s0.s_m).max(0.0),
            abs_k0: s0.kappa_1_per_m.abs(),
            abs_k1: s1.kappa_1_per_m.abs(),
            bank: s0.banking_rad,
            grade: s0.grade_rad,
        };
        let v_prev = rk2_backward_step(v_prof[next], g, vehicle, aero);
        if v_prev < v_prof[i] {
            v_prof[i] = v_prev;
        }
    }
}

fn find_min_index(vals: &[f64]) -> usize {
    let mut best_i = 0usize;
    let mut best_v = f64::INFINITY;
    for (i, &v) in vals.iter().enumerate() {
        if v < best_v {
            best_v = v;
            best_i = i;
        }
    }
    best_i
}
