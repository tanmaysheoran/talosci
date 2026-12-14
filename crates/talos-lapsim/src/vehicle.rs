//! Vehicle parameters, load-sensitive tire model, and AeroMap response-surface interpolation.

use serde::{Deserialize, Serialize};

use crate::track::{LapSimError, Result};

/// Ride-height and yaw aerodynamic response surface.
///
/// Follows standard motorsport/aerospace sign convention:
/// `cl` is negative for downforce (e.g., `-2.84`), `cd` is positive (`0.91`),
/// and `front_balance_pct` is percentage of downforce on the front axle (`45.0` = 45% front).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AeroMap {
    /// Reference area `S` in m^2 used with `cl` and `cd`.
    #[serde(default = "default_ref_area")]
    pub reference_area_m2: f64,
    /// Static ride height in mm at zero speed.
    #[serde(default = "default_static_rh")]
    pub static_ride_height_mm: f64,
    /// Minimum mechanical ride height under full aero squat (mm).
    #[serde(default = "default_min_rh")]
    pub min_ride_height_mm: f64,
    /// Ride-height squat compliance in mm per kN of total downforce.
    #[serde(default = "default_squat")]
    pub squat_mm_per_kn: f64,
    /// Sorted ride-height grid points (mm). If empty, scalar baseline values are used.
    #[serde(default)]
    pub ride_heights_mm: Vec<f64>,
    /// Sorted yaw-angle grid points (deg).
    #[serde(default)]
    pub yaw_angles_deg: Vec<f64>,
    /// 2D grid `[rh_idx][yaw_idx]` of `cl` (negative = downforce).
    #[serde(default)]
    pub cl_grid: Vec<Vec<f64>>,
    /// 2D grid `[rh_idx][yaw_idx]` of `cd` (positive = drag).
    #[serde(default)]
    pub cd_grid: Vec<Vec<f64>>,
    /// 2D grid `[rh_idx][yaw_idx]` of `front_balance_pct`.
    #[serde(default)]
    pub front_balance_grid: Vec<Vec<f64>>,
    /// Fallback scalar values (used when grids are empty).
    #[serde(default = "default_cl")]
    pub cl: f64,
    #[serde(default = "default_cd")]
    pub cd: f64,
    #[serde(default = "default_balance")]
    pub front_balance_pct: f64,
}

fn default_ref_area() -> f64 {
    1.1
}
fn default_static_rh() -> f64 {
    35.0
}
fn default_min_rh() -> f64 {
    15.0
}
fn default_squat() -> f64 {
    1.5
}
fn default_cl() -> f64 {
    -2.5
}
fn default_cd() -> f64 {
    0.95
}
fn default_balance() -> f64 {
    45.0
}

impl Default for AeroMap {
    fn default() -> Self {
        Self {
            reference_area_m2: default_ref_area(),
            static_ride_height_mm: default_static_rh(),
            min_ride_height_mm: default_min_rh(),
            squat_mm_per_kn: default_squat(),
            ride_heights_mm: Vec::new(),
            yaw_angles_deg: Vec::new(),
            cl_grid: Vec::new(),
            cd_grid: Vec::new(),
            front_balance_grid: Vec::new(),
            cl: default_cl(),
            cd: default_cd(),
            front_balance_pct: default_balance(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AeroEval {
    pub cl: f64,
    pub cd: f64,
    pub front_balance_pct: f64,
    pub downforce_n: f64,
    pub drag_n: f64,
}

impl AeroMap {
    /// Evaluate aerodynamic forces at vehicle speed `v_ms`, yaw `yaw_deg`, and air density `rho`.
    pub fn eval(&self, v_ms: f64, yaw_deg: f64, rho: f64) -> AeroEval {
        let q_s = 0.5 * rho * v_ms * v_ms * self.reference_area_m2;
        if self.ride_heights_mm.is_empty()
            || self.yaw_angles_deg.is_empty()
            || self.cl_grid.is_empty()
        {
            return AeroEval {
                cl: self.cl,
                cd: self.cd,
                front_balance_pct: self.front_balance_pct,
                downforce_n: (-self.cl) * q_s,
                drag_n: self.cd.max(0.0) * q_s,
            };
        }

        // Fixed-point ride-height squat iteration (2 steps converges to < 0.01 mm).
        let mut rh = self.static_ride_height_mm;
        let mut cl = self.cl;
        let mut cd = self.cd;
        let mut bal = self.front_balance_pct;

        for _ in 0..3 {
            cl = bilinear(
                &self.ride_heights_mm,
                &self.yaw_angles_deg,
                &self.cl_grid,
                rh,
                yaw_deg.abs(),
            );
            cd = bilinear(
                &self.ride_heights_mm,
                &self.yaw_angles_deg,
                &self.cd_grid,
                rh,
                yaw_deg.abs(),
            );
            bal = if self.front_balance_grid.is_empty() {
                self.front_balance_pct
            } else {
                bilinear(
                    &self.ride_heights_mm,
                    &self.yaw_angles_deg,
                    &self.front_balance_grid,
                    rh,
                    yaw_deg.abs(),
                )
            };
            let df_kn = ((-cl) * q_s).max(0.0) / 1000.0;
            rh = (self.static_ride_height_mm - self.squat_mm_per_kn * df_kn)
                .max(self.min_ride_height_mm);
        }

        AeroEval {
            cl,
            cd,
            front_balance_pct: bal,
            downforce_n: (-cl) * q_s,
            drag_n: cd.max(0.0) * q_s,
        }
    }
}

fn bilinear(xs: &[f64], ys: &[f64], grid: &[Vec<f64>], x: f64, y: f64) -> f64 {
    let (i0, i1, tx) = find_bracket(xs, x);
    let (j0, j1, ty) = find_bracket(ys, y);

    let g00 = grid[i0][j0];
    let g01 = grid[i0][j1];
    let g10 = grid[i1][j0];
    let g11 = grid[i1][j1];

    let a = g00 + (g01 - g00) * ty;
    let b = g10 + (g11 - g10) * ty;
    a + (b - a) * tx
}

fn find_bracket(axis: &[f64], val: f64) -> (usize, usize, f64) {
    if axis.len() <= 1 || val <= axis[0] {
        return (0, 0, 0.0);
    }
    let last = axis.len() - 1;
    if val >= axis[last] {
        return (last, last, 0.0);
    }
    for i in 0..last {
        if val >= axis[i] && val <= axis[i + 1] {
            let span = axis[i + 1] - axis[i];
            let t = if span.abs() < 1e-12 {
                0.0
            } else {
                (val - axis[i]) / span
            };
            return (i, i + 1, t);
        }
    }
    (last, last, 0.0)
}

/// Complete vehicle & tire model parameters for the QSS G-G-V lap-time solver.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VehicleParams {
    pub mass_kg: f64,
    #[serde(default = "default_g")]
    pub g_ms2: f64,
    #[serde(default = "default_rho")]
    pub air_density_kg_m3: f64,
    /// Peak tire friction coefficient `mu0` at nominal single-wheel vertical load `tire_fz0_n`.
    pub tire_mu0: f64,
    /// Linear load sensitivity `k_mu` (1/N): `mu(Fz_w) = mu0 - k_mu * (Fz_w - Fz0)`.
    #[serde(default)]
    pub tire_load_sensitivity: f64,
    /// Reference single-wheel vertical load `Fz0` (N). Defaults to `0.25 * m * g` if `<= 0`.
    #[serde(default)]
    pub tire_fz0_n: f64,
    /// Minimum physical tire friction floor.
    #[serde(default = "default_mu_min")]
    pub tire_mu_min: f64,
    /// Longitudinal-to-lateral grip multiplier (default 1.0).
    #[serde(default = "default_one")]
    pub tire_long_scale: f64,
    /// Ideal front aero balance matching static weight distribution (%).
    #[serde(default = "default_balance")]
    pub target_front_balance_pct: f64,
    /// Lateral grip penalty per percentage point of aero balance mismatch beyond 1% deadband.
    #[serde(default = "default_bal_pen")]
    pub balance_penalty_per_pct: f64,
    /// Peak powertrain output at crank/motor (kW).
    pub power_kw: f64,
    /// Drivetrain mechanical efficiency (0..1].
    #[serde(default = "default_eff")]
    pub drivetrain_eff: f64,
    /// Low-speed gearing/torque force cap at driven wheels (N).
    pub max_wheel_force_n: f64,
    /// Gear-limited top speed (m/s).
    pub v_max_gear_ms: f64,
    /// Rolling resistance coefficient `C_rr`.
    #[serde(default = "default_crr")]
    pub rolling_resistance_crr: f64,
    /// Braking system deceleration cap in `g` (actual braking is `min(tire_grip, max_brake_g)`).
    #[serde(default = "default_brake_g")]
    pub max_brake_g: f64,
    /// Driven axle traction fraction for acceleration (e.g., `0.55` RWD, `1.0` AWD).
    #[serde(default = "default_driven_frac")]
    pub driven_weight_fraction: f64,
}

fn default_g() -> f64 {
    9.80665
}
fn default_rho() -> f64 {
    1.225
}
fn default_mu_min() -> f64 {
    0.5
}
fn default_one() -> f64 {
    1.0
}
fn default_bal_pen() -> f64 {
    0.008
}
fn default_eff() -> f64 {
    0.92
}
fn default_crr() -> f64 {
    0.015
}
fn default_brake_g() -> f64 {
    4.5
}
fn default_driven_frac() -> f64 {
    0.62
}

impl VehicleParams {
    pub fn validate(&self) -> Result<()> {
        if self.mass_kg <= 0.0 || !self.mass_kg.is_finite() {
            return Err(LapSimError::InvalidVehicle(
                "mass_kg must be positive".into(),
            ));
        }
        if self.tire_mu0 <= 0.0 || !self.tire_mu0.is_finite() {
            return Err(LapSimError::InvalidVehicle(
                "tire_mu0 must be positive".into(),
            ));
        }
        if self.power_kw <= 0.0 || self.max_wheel_force_n <= 0.0 || self.v_max_gear_ms <= 0.0 {
            return Err(LapSimError::InvalidVehicle(
                "power_kw, max_wheel_force_n, and v_max_gear_ms must be positive".into(),
            ));
        }
        Ok(())
    }

    #[inline]
    pub fn nominal_wheel_load_n(&self) -> f64 {
        if self.tire_fz0_n > 0.0 {
            self.tire_fz0_n
        } else {
            0.25 * self.mass_kg * self.g_ms2
        }
    }

    /// Load-sensitive tire friction coefficient `mu(Fz_total)`.
    #[inline]
    pub fn tire_mu(&self, total_fz_n: f64) -> f64 {
        let fz_wheel = (total_fz_n * 0.25).max(0.0);
        let fz0 = self.nominal_wheel_load_n();
        let mu = self.tire_mu0 - self.tire_load_sensitivity * (fz_wheel - fz0);
        mu.clamp(self.tire_mu_min, self.tire_mu0 * 1.5)
    }

    /// Lateral grip efficiency factor in `(0.5, 1.0]` accounting for front/rear aero balance mismatch.
    #[inline]
    pub fn aero_balance_efficiency(&self, aero: &AeroEval, total_fz_n: f64) -> f64 {
        if total_fz_n <= 1e-6 || aero.downforce_n <= 0.0 || self.balance_penalty_per_pct <= 0.0 {
            return 1.0;
        }
        let aero_share = (aero.downforce_n / total_fz_n).clamp(0.0, 1.0);
        let mismatch = (aero.front_balance_pct - self.target_front_balance_pct).abs();
        let excess = (mismatch - 1.0).max(0.0);
        (1.0 - aero_share * self.balance_penalty_per_pct * excess).clamp(0.55, 1.0)
    }

    /// Maximum steady-state lateral acceleration (m/s^2) at speed `v_ms` and road banking `banking_rad`.
    #[inline]
    pub fn max_lat_accel(&self, _v_ms: f64, aero: &AeroEval, banking_rad: f64) -> f64 {
        let fz_normal = (self.mass_kg * self.g_ms2 * banking_rad.cos() + aero.downforce_n)
            .max(0.1 * self.mass_kg * self.g_ms2);
        let mu = self.tire_mu(fz_normal);
        let eff = self.aero_balance_efficiency(aero, fz_normal);
        (fz_normal * mu * eff) / self.mass_kg + self.g_ms2 * banking_rad.sin()
    }

    /// Maximum longitudinal tire braking acceleration (m/s^2) at speed `v_ms` (pure tire force, before aero drag).
    #[inline]
    pub fn max_tire_brake_accel(&self, aero: &AeroEval) -> f64 {
        let fz_total =
            (self.mass_kg * self.g_ms2 + aero.downforce_n).max(0.1 * self.mass_kg * self.g_ms2);
        let mu = self.tire_mu(fz_total) * self.tire_long_scale;
        let tire_a = (fz_total * mu) / self.mass_kg;
        tire_a.min(self.max_brake_g * self.g_ms2)
    }

    /// Maximum longitudinal tire drive traction acceleration (m/s^2) at speed `v_ms` (pure tire limit).
    #[inline]
    pub fn max_tire_drive_accel(&self, aero: &AeroEval) -> f64 {
        let fz_total =
            (self.mass_kg * self.g_ms2 + aero.downforce_n).max(0.1 * self.mass_kg * self.g_ms2);
        let fz_driven = fz_total * self.driven_weight_fraction.clamp(0.1, 1.0);
        let mu = self.tire_mu(fz_total) * self.tire_long_scale;
        (fz_driven * mu) / self.mass_kg
    }

    /// Powertrain wheel drive force (N) at speed `v_ms`.
    #[inline]
    pub fn powertrain_force_n(&self, v_ms: f64) -> f64 {
        let eff_power_w = self.power_kw * 1000.0 * self.drivetrain_eff;
        let power_force = eff_power_w / v_ms.max(0.5);
        self.max_wheel_force_n.min(power_force)
    }

    /// Rolling resistance force (N).
    #[inline]
    pub fn rolling_resistance_n(&self, aero: &AeroEval) -> f64 {
        let fz = (self.mass_kg * self.g_ms2 + aero.downforce_n).max(0.0);
        self.rolling_resistance_crr * fz
    }

    /// Realistic FSAE electric/IC car preset for tests & starter examples.
    pub fn fsae_default() -> Self {
        Self {
            mass_kg: 265.0, // 195 kg car + 70 kg driver
            g_ms2: 9.80665,
            air_density_kg_m3: 1.225,
            tire_mu0: 1.55,
            tire_load_sensitivity: 0.00018,
            tire_fz0_n: 650.0,
            tire_mu_min: 0.8,
            tire_long_scale: 1.0,
            target_front_balance_pct: 45.0,
            balance_penalty_per_pct: 0.008,
            power_kw: 80.0,
            drivetrain_eff: 0.92,
            max_wheel_force_n: 4200.0,
            v_max_gear_ms: 36.0, // ~130 km/h
            rolling_resistance_crr: 0.015,
            max_brake_g: 2.8,
            driven_weight_fraction: 0.65,
        }
    }

    /// Realistic F1 preset for Monza/Spa/Monaco trade-off demos.
    pub fn f1_default() -> Self {
        Self {
            mass_kg: 798.0,
            g_ms2: 9.80665,
            air_density_kg_m3: 1.225,
            tire_mu0: 1.85,
            tire_load_sensitivity: 0.000045,
            tire_fz0_n: 2000.0,
            tire_mu_min: 1.0,
            tire_long_scale: 1.0,
            target_front_balance_pct: 45.0,
            balance_penalty_per_pct: 0.012,
            power_kw: 735.0,
            drivetrain_eff: 0.94,
            max_wheel_force_n: 14500.0,
            v_max_gear_ms: 98.0, // ~353 km/h
            rolling_resistance_crr: 0.012,
            max_brake_g: 5.5,
            driven_weight_fraction: 0.62,
        }
    }
}
