//! TalosCI Deterministic Rust QSS Lap-Time Simulator (`talos-lapsim`).
//!
//! Solves quasi-steady-state G-G-V lap-time profiles across built-in F1 (`monza`, `spa`,
//! `monaco`) and Formula Student / FSAE (`fsae_skidpad`, `fsae_accel_75m`, `fsae_autocross`,
//! `fsae_endurance`) circuit suites in < 5 ms per circuit.

pub mod solver;
pub mod track;
pub mod vehicle;

pub use solver::{simulate_lap, LapResult, TracePoint};
pub use track::{
    builtin_track, builtin_track_names, LapSimError, Result, Track, TrackSample, TrackSegment,
    TrackSpec,
};
pub use vehicle::{AeroEval, AeroMap, VehicleParams};

pub fn lapsim_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Run a multi-circuit lap-time suite and compute weighted lap time.
pub fn simulate_suite(
    circuits: &[String],
    vehicle: &VehicleParams,
    aero: &AeroMap,
) -> Result<Vec<LapResult>> {
    circuits
        .iter()
        .map(|name| {
            let track = builtin_track(name)?;
            simulate_lap(&track, vehicle, aero)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytical_skidpad_closed_form_parity_within_0_1_pct() {
        // Zero aero, zero load sensitivity -> exact analytical circle speed:
        // v = sqrt(mu * g * R), T = 2 * pi * R / v
        let track = builtin_track("fsae_skidpad").unwrap();
        let mut veh = VehicleParams::fsae_default();
        veh.tire_load_sensitivity = 0.0;
        veh.tire_mu0 = 1.50;
        let aero = AeroMap {
            cl: 0.0,
            cd: 0.0,
            ..AeroMap::default()
        };

        let res = simulate_lap(&track, &veh, &aero).unwrap();
        let r = 9.125f64;
        let v_exact = (veh.tire_mu0 * veh.g_ms2 * r).sqrt();
        let t_exact = 2.0 * std::f64::consts::PI * r / v_exact;
        let err_pct = ((res.lap_time_s - t_exact).abs() / t_exact) * 100.0;
        assert!(
            err_pct < 0.05,
            "skidpad analytical parity failed: sim={:.6}s exact={:.6}s err={:.4}%",
            res.lap_time_s,
            t_exact,
            err_pct
        );
    }

    #[test]
    fn analytical_accel_75m_closed_form_parity_within_0_1_pct() {
        // Pure constant acceleration (traction-limited, zero aero/rolling drag):
        // a = mu * g * driven_frac, t = sqrt(2 * 75 / a)
        let track = builtin_track("fsae_accel_75m").unwrap();
        let mut veh = VehicleParams::fsae_default();
        veh.tire_load_sensitivity = 0.0;
        veh.tire_mu0 = 1.40;
        veh.driven_weight_fraction = 1.0;
        veh.rolling_resistance_crr = 0.0;
        veh.power_kw = 5000.0; // non-power-limited so pure constant traction accel
        veh.max_wheel_force_n = 100_000.0;
        veh.v_max_gear_ms = 100.0;
        let aero = AeroMap {
            cl: 0.0,
            cd: 0.0,
            ..AeroMap::default()
        };

        let res = simulate_lap(&track, &veh, &aero).unwrap();
        let a_exact = veh.tire_mu0 * veh.g_ms2;
        let t_exact = (2.0 * 75.0 / a_exact).sqrt();
        let err_pct = ((res.lap_time_s - t_exact).abs() / t_exact) * 100.0;
        assert!(
            err_pct < 0.05,
            "75m accel analytical parity failed: sim={:.6}s exact={:.6}s err={:.4}%",
            res.lap_time_s,
            t_exact,
            err_pct
        );
    }

    #[test]
    fn monza_vs_monaco_aero_tradeoff_is_physically_accurate() {
        let f1 = VehicleParams::f1_default();
        // Low-drag Monza trim vs High-downforce Monaco trim
        let low_drag = AeroMap {
            reference_area_m2: 1.4,
            cl: -3.2,
            cd: 0.82,
            front_balance_pct: 45.0,
            ..AeroMap::default()
        };
        let high_df = AeroMap {
            reference_area_m2: 1.4,
            cl: -4.6,
            cd: 1.28,
            front_balance_pct: 45.0,
            ..AeroMap::default()
        };

        let monza = builtin_track("monza").unwrap();
        let monaco = builtin_track("monaco").unwrap();

        let monza_low = simulate_lap(&monza, &f1, &low_drag).unwrap();
        let monza_high = simulate_lap(&monza, &f1, &high_df).unwrap();
        let monaco_low = simulate_lap(&monaco, &f1, &low_drag).unwrap();
        let monaco_high = simulate_lap(&monaco, &f1, &high_df).unwrap();

        // Low drag MUST beat high drag at Monza (higher top speed & faster lap)
        assert!(
            monza_low.top_speed_ms > monza_high.top_speed_ms + 3.0,
            "expected low-drag higher Monza v_max: {:.1} vs {:.1}",
            monza_low.top_speed_ms,
            monza_high.top_speed_ms
        );
        assert!(
            monza_low.lap_time_s < monza_high.lap_time_s,
            "expected low-drag faster at Monza: {:.2}s vs {:.2}s",
            monza_low.lap_time_s,
            monza_high.lap_time_s
        );

        // High downforce MUST beat low drag at Monaco!
        assert!(
            monaco_high.lap_time_s < monaco_low.lap_time_s,
            "expected high-df faster at Monaco: {:.2}s vs {:.2}s",
            monaco_high.lap_time_s,
            monaco_low.lap_time_s
        );
    }

    #[test]
    fn all_builtin_circuits_run_cleanly_and_deterministically() {
        let fsae = VehicleParams::fsae_default();
        let f1 = VehicleParams::f1_default();
        let aero = AeroMap::default();
        for &name in builtin_track_names() {
            let track = builtin_track(name).unwrap();
            let veh = if track.category == "f1" { &f1 } else { &fsae };
            let r1 = simulate_lap(&track, veh, &aero).unwrap();
            let r2 = simulate_lap(&track, veh, &aero).unwrap();
            println!(
                "{:<16} {:>7.1} m | lap={:>6.2}s | vmax={:>5.1} km/h | max_ay={:>4.2}g | src={}",
                name,
                r1.track_length_m,
                r1.lap_time_s,
                r1.top_speed_ms * 3.6,
                r1.max_lat_g,
                track.source
            );
            assert_eq!(r1.lap_time_s.to_bits(), r2.lap_time_s.to_bits());
            assert!(r1.lap_time_s > 2.0 && r1.lap_time_s < 200.0);
        }
    }
}
