"""Golden-fixture physics validation suite (PLAN.md §2.3 item 5).

Guards against silent physics drift in:
1. Analytical FSAE Skidpad steady-state circle parity (< 0.1% tolerance), both dry & with downforce
2. Analytical FSAE 75m Acceleration closed-form ODE parity (< 0.1% tolerance)
3. NACA 0012 and NACA 2412 airfoil polars vs NASA / Abbott & von Doenhoff reference data
4. Deterministic Rust <-> Python bit-identical lap-time & derivation-key repeatability
5. Real-GPS Monza vs Monaco F1 aerodynamic drag/downforce trade-off
"""

from __future__ import annotations

import math

import pytest
from talos_ci import builtin_circuits, derivation_key, simulate_lap
from talos_ci.workers.aero_fast import evaluate_airfoil_polar


def _base_fsae_vehicle() -> dict[str, float]:
    return {
        "mass_kg": 265.0,
        "g_ms2": 9.80665,
        "air_density_kg_m3": 1.225,
        "tire_mu0": 1.50,
        "tire_load_sensitivity": 0.0,
        "tire_fz0_n": 650.0,
        "tire_mu_min": 0.5,
        "tire_long_scale": 1.0,
        "target_front_balance_pct": 45.0,
        "balance_penalty_per_pct": 0.0,
        "power_kw": 80.0,
        "drivetrain_eff": 0.92,
        "max_wheel_force_n": 4200.0,
        "v_max_gear_ms": 40.0,
        "rolling_resistance_crr": 0.015,
        "max_brake_g": 3.0,
        "driven_weight_fraction": 0.65,
    }


def test_analytical_skidpad_parity_zero_aero_and_with_downforce() -> None:
    """Closed-form FSAE Skidpad circle speed & lap time must match Rust solver within < 0.1%."""
    r = 9.125  # Exact FSAE centerline radius (18.25 m diameter)
    veh = _base_fsae_vehicle()
    g = veh["g_ms2"]
    m = veh["mass_kg"]
    mu = veh["tire_mu0"]
    rho = veh["air_density_kg_m3"]

    # Case A: Pure mechanical grip (zero aero)
    aero_zero = {"reference_area_m2": 1.15, "cl": 0.0, "cd": 0.0, "front_balance_pct": 45.0}
    res_zero = simulate_lap("fsae_skidpad", veh, aero_zero)
    v_exact_a = math.sqrt(mu * g * r)
    t_exact_a = (2.0 * math.pi * r) / v_exact_a
    err_a_pct = abs(res_zero["lap_time_s"] - t_exact_a) / t_exact_a * 100.0
    assert err_a_pct < 0.1, f"Zero-aero skidpad err={err_a_pct:.4f}% (sim={res_zero['lap_time_s']}, exact={t_exact_a})"

    # Case B: Exact closed-form with aerodynamic downforce:
    # m * v^2 / R = mu * (m * g + 0.5 * rho * S * (-CL) * v^2)
    # => v^2 = (m * g * mu * R) / (m - 0.5 * rho * S * (-CL) * mu * R)
    s_ref = 1.15
    cl = -3.0
    aero_df = {"reference_area_m2": s_ref, "cl": cl, "cd": 1.1, "front_balance_pct": 45.0}
    res_df = simulate_lap("fsae_skidpad", veh, aero_df)
    denom = m - 0.5 * rho * s_ref * (-cl) * mu * r
    v_exact_b = math.sqrt((m * g * mu * r) / denom)
    t_exact_b = (2.0 * math.pi * r) / v_exact_b
    err_b_pct = abs(res_df["lap_time_s"] - t_exact_b) / t_exact_b * 100.0
    assert err_b_pct < 0.1, f"Downforce skidpad err={err_b_pct:.4f}% (sim={res_df['lap_time_s']}, exact={t_exact_b})"
    assert res_df["lap_time_s"] < res_zero["lap_time_s"]


def test_analytical_75m_acceleration_parity() -> None:
    """Closed-form 75m standing-start acceleration (traction-limited + power-limited) < 0.1%."""
    veh = _base_fsae_vehicle()
    veh["rolling_resistance_crr"] = 0.0
    veh["driven_weight_fraction"] = 1.0
    veh["tire_mu0"] = 1.40
    veh["v_max_gear_ms"] = 100.0
    aero_zero = {"reference_area_m2": 1.0, "cl": 0.0, "cd": 0.0, "front_balance_pct": 45.0}

    # Case A: Pure constant traction acceleration: a = mu * g, t = sqrt(2 * 75 / a)
    veh_const = dict(veh, power_kw=5000.0, max_wheel_force_n=100_000.0)
    res_a = simulate_lap("fsae_accel_75m", veh_const, aero_zero)
    a0 = veh_const["tire_mu0"] * veh_const["g_ms2"]
    t_exact_a = math.sqrt(2.0 * 75.0 / a0)
    err_a_pct = abs(res_a["lap_time_s"] - t_exact_a) / t_exact_a * 100.0
    assert err_a_pct < 0.1, f"Constant-accel 75m err={err_a_pct:.4f}%"

    # Case B: Exact two-phase traction-limited -> constant-power analytic integral (zero drag):
    # Phase 1 (0 -> v_t): F = F_max = m * a0; s1 = v_t^2 / (2 a0), t1 = v_t / a0
    # Phase 2 (v_t -> v_f): m * v * dv/ds = P_eff / v => v^3 - v_t^3 = (3 P_eff / m) * (L - s1)
    # and dt/dv = m * v / P_eff => t2 = (m / (2 P_eff)) * (v_f^2 - v_t^2)
    veh_pow = dict(veh, power_kw=75.0, drivetrain_eff=0.92, max_wheel_force_n=100_000.0)
    p_eff = veh_pow["power_kw"] * 1000.0 * veh_pow["drivetrain_eff"]
    m = veh_pow["mass_kg"]
    f_tire = m * a0
    v_t = p_eff / f_tire
    s1 = (v_t**2) / (2.0 * a0)
    t1 = v_t / a0
    v_f = (v_t**3 + (3.0 * p_eff / m) * (75.0 - s1)) ** (1.0 / 3.0)
    t2 = (m / (2.0 * p_eff)) * (v_f**2 - v_t**2)
    t_exact_b = t1 + t2

    res_b = simulate_lap("fsae_accel_75m", veh_pow, aero_zero)
    err_b_pct = abs(res_b["lap_time_s"] - t_exact_b) / t_exact_b * 100.0
    assert err_b_pct < 0.1, (
        f"Power-limited 75m accel err={err_b_pct:.4f}% "
        f"(sim={res_b['lap_time_s']:.5f}s, exact={t_exact_b:.5f}s)"
    )


def test_naca0012_and_naca2412_polars_match_nasa_reference() -> None:
    """Verify NeuralFoil 2D section polars against NASA / Abbott & von Doenhoff reference data."""
    # NACA 0012 at Re = 1e6 (symmetric airfoil)
    p0012 = evaluate_airfoil_polar("0012", [0.0, 4.0, 8.0, 12.0], reynolds=1.0e6)
    cl0, cl4, cl8, cl12 = [float(x) for x in p0012["cl"]]
    cd0 = float(p0012["cd"][0])

    assert abs(cl0) < 0.02, f"NACA 0012 CL(0) should be ~0, got {cl0}"
    assert 0.38 <= cl4 <= 0.48, f"NACA 0012 CL(4 deg) expected ~0.43, got {cl4}"
    assert 0.004 <= cd0 <= 0.008, f"NACA 0012 CD(0) out of NASA range, got {cd0}"
    slope_per_deg = (cl8 - cl0) / 8.0
    assert 0.095 <= slope_per_deg <= 0.120, f"NACA 0012 dCL/dalpha={slope_per_deg}/deg"
    assert 0.80 <= cl8 <= 0.98
    assert 1.12 <= cl12 <= 1.38

    # NACA 2412 at Re = 1e6 (2% camber at 40% chord; alpha_L0 ~ -2.1 deg, CL(0) ~ 0.24)
    p2412 = evaluate_airfoil_polar("2412", [-2.0, 0.0, 4.0, 8.0], reynolds=1.0e6)
    cl_m2, cl_0, cl_4, cl_8 = [float(x) for x in p2412["cl"]]
    cd_0 = float(p2412["cd"][1])

    assert abs(cl_m2) < 0.08, f"NACA 2412 CL(-2 deg) near zero lift expected, got {cl_m2}"
    assert 0.18 <= cl_0 <= 0.29, f"NACA 2412 CL(0) expected ~0.24, got {cl_0}"
    assert 0.60 <= cl_4 <= 0.78
    assert 0.98 <= cl_8 <= 1.18
    assert 0.004 <= cd_0 <= 0.0085


def test_deterministic_rust_python_bit_identical_repeatability() -> None:
    """Repeated Rust lap-sim runs and derivation keys must be bit-identical."""
    veh = _base_fsae_vehicle()
    aero = {"reference_area_m2": 1.15, "cl": -2.8, "cd": 0.95, "front_balance_pct": 45.0}

    for circuit in builtin_circuits():
        r1 = simulate_lap(circuit, veh, aero)
        r2 = simulate_lap(circuit, veh, aero)
        assert r1["lap_time_s"] == r2["lap_time_s"]
        assert r1["sector_times_s"] == r2["sector_times_s"]
        assert len(r1["trace"]) == len(r2["trace"]) > 10

    k1 = derivation_key("lap_sim", {"a": "00" * 32}, {"z": 1, "a": [2, 3]}, "lapsim:v0.1")
    k2 = derivation_key("lap_sim", {"a": "00" * 32}, {"a": [2, 3], "z": 1}, "lapsim:v0.1")
    assert k1 == k2 and len(k1) == 64


@pytest.mark.parametrize("circuit_pair", [("monza", "monaco")])
def test_real_gps_monza_vs_monaco_aero_tradeoff(circuit_pair: tuple[str, str]) -> None:
    """Low-drag package wins real-GPS Monza; high-downforce package wins real-GPS Monaco."""
    f1 = {
        "mass_kg": 798.0,
        "g_ms2": 9.80665,
        "air_density_kg_m3": 1.225,
        "tire_mu0": 1.85,
        "tire_load_sensitivity": 0.000045,
        "tire_fz0_n": 2000.0,
        "tire_mu_min": 1.0,
        "tire_long_scale": 1.0,
        "target_front_balance_pct": 45.0,
        "balance_penalty_per_pct": 0.012,
        "power_kw": 735.0,
        "drivetrain_eff": 0.94,
        "max_wheel_force_n": 14500.0,
        "v_max_gear_ms": 98.0,
        "rolling_resistance_crr": 0.012,
        "max_brake_g": 5.5,
        "driven_weight_fraction": 0.62,
    }
    low_drag = {"reference_area_m2": 1.4, "cl": -3.2, "cd": 0.82, "front_balance_pct": 45.0}
    high_df = {"reference_area_m2": 1.4, "cl": -4.6, "cd": 1.28, "front_balance_pct": 45.0}

    monza_low = simulate_lap(circuit_pair[0], f1, low_drag)
    monza_high = simulate_lap(circuit_pair[0], f1, high_df)
    monaco_low = simulate_lap(circuit_pair[1], f1, low_drag)
    monaco_high = simulate_lap(circuit_pair[1], f1, high_df)

    assert monza_low["lap_time_s"] < monza_high["lap_time_s"]
    assert monza_low["top_speed_ms"] > monza_high["top_speed_ms"] + 3.0
    assert monaco_high["lap_time_s"] < monaco_low["lap_time_s"]
