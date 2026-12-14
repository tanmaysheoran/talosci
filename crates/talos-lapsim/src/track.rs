//! Track centerline, real GPS/SLAM waypoint spline discretization, curvature extraction,
//! and built-in F1 / FSAE circuit definitions.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LapSimError {
    #[error("invalid track definition: {0}")]
    InvalidTrack(String),
    #[error("invalid vehicle parameters: {0}")]
    InvalidVehicle(String),
    #[error("unknown built-in circuit: {0}")]
    UnknownCircuit(String),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, LapSimError>;

/// Compact geometric segment for rulebook or synthetic track JSON files.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TrackSegment {
    Straight {
        length_m: f64,
        #[serde(default)]
        grade_pct: f64,
    },
    Corner {
        radius_m: f64,
        arc_deg: f64,
        /// `"left"` (+1) or `"right"` (-1).
        #[serde(default = "default_dir")]
        direction: String,
        #[serde(default)]
        banking_deg: f64,
        #[serde(default)]
        grade_pct: f64,
    },
}

fn default_dir() -> String {
    "right".to_string()
}

/// Declarative track specification: supports real `(x_m, y_m)` waypoints (GPS/SLAM),
/// geometric segments, or pre-discretized samples.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackSpec {
    pub name: String,
    pub category: String,
    #[serde(default)]
    pub source: String,
    #[serde(default = "default_true")]
    pub closed_loop: bool,
    #[serde(default)]
    pub standing_start: bool,
    #[serde(default = "default_step")]
    pub step_m: f64,
    /// Optional Gaussian smoothing half-width (m) applied to spline-extracted curvature.
    #[serde(default = "default_smoothing")]
    pub smoothing_window_m: f64,
    /// Optional physical curvature cap `|kappa| <= max_curvature_1_per_m` to guard noisy GPS corners.
    #[serde(default)]
    pub max_curvature_1_per_m: Option<f64>,
    /// Optional sector boundary fractions in `(0, 1)`, e.g. `[0.33, 0.67]`.
    #[serde(default)]
    pub sector_splits: Vec<f64>,
    /// Real metric `(x_m, y_m)` centerline coordinates (preferred for real circuits).
    #[serde(default)]
    pub waypoints: Vec<[f64; 2]>,
    #[serde(default)]
    pub segments: Vec<TrackSegment>,
    #[serde(default)]
    pub samples: Vec<TrackSample>,
}

fn default_true() -> bool {
    true
}

fn default_step() -> f64 {
    1.0
}

fn default_smoothing() -> f64 {
    8.0
}

/// Single discretized centerline sample along track distance `s_m`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct TrackSample {
    pub s_m: f64,
    #[serde(default)]
    pub x_m: f64,
    #[serde(default)]
    pub y_m: f64,
    /// Signed curvature `kappa = +/- 1 / R` in `1/m` (`0` on straights).
    pub kappa_1_per_m: f64,
    #[serde(default)]
    pub banking_rad: f64,
    #[serde(default)]
    pub grade_rad: f64,
}

/// Discretized track ready for the QSS solver.
#[derive(Debug, Clone)]
pub struct Track {
    pub name: String,
    pub category: String,
    pub source: String,
    pub closed_loop: bool,
    pub standing_start: bool,
    pub total_length_m: f64,
    pub sector_end_m: Vec<f64>,
    pub samples: Vec<TrackSample>,
}

impl Track {
    pub fn from_spec(spec: &TrackSpec) -> Result<Self> {
        let samples = if !spec.samples.is_empty() {
            spec.samples.clone()
        } else if !spec.waypoints.is_empty() {
            discretize_waypoints(
                &spec.waypoints,
                spec.step_m.max(0.1),
                spec.closed_loop,
                spec.smoothing_window_m,
                spec.max_curvature_1_per_m,
            )?
        } else if !spec.segments.is_empty() {
            discretize_segments(&spec.segments, spec.step_m.max(0.05), spec.closed_loop)?
        } else {
            return Err(LapSimError::InvalidTrack(format!(
                "track '{}' has no waypoints, segments, or samples",
                spec.name
            )));
        };

        if samples.len() < 2 {
            return Err(LapSimError::InvalidTrack(format!(
                "track '{}' must have at least 2 samples",
                spec.name
            )));
        }

        let total_length_m = samples.last().unwrap().s_m;
        if total_length_m <= 0.0 {
            return Err(LapSimError::InvalidTrack(format!(
                "track '{}' has non-positive total length",
                spec.name
            )));
        }

        let mut sector_end_m: Vec<f64> = spec
            .sector_splits
            .iter()
            .filter(|&&f| f > 0.0 && f < 1.0)
            .map(|&f| f * total_length_m)
            .collect();
        sector_end_m.sort_by(f64::total_cmp);
        sector_end_m.push(total_length_m);

        Ok(Self {
            name: spec.name.clone(),
            category: spec.category.clone(),
            source: spec.source.clone(),
            closed_loop: spec.closed_loop,
            standing_start: spec.standing_start,
            total_length_m,
            sector_end_m,
            samples,
        })
    }

    pub fn from_json(json_str: &str) -> Result<Self> {
        let spec: TrackSpec = serde_json::from_str(json_str)?;
        Self::from_spec(&spec)
    }
}

/// Resample real `(x_m, y_m)` centerline waypoints via a centripetal Catmull-Rom spline
/// (guaranteed cusp-free on uneven GPS spacing) and extract smoothed signed curvature `kappa(s)`.
fn discretize_waypoints(
    waypoints: &[[f64; 2]],
    step_m: f64,
    closed_loop: bool,
    smoothing_window_m: f64,
    max_curvature: Option<f64>,
) -> Result<Vec<TrackSample>> {
    let m = waypoints.len();
    if m < 4 {
        return Err(LapSimError::InvalidTrack(
            "waypoint track requires at least 4 waypoints".into(),
        ));
    }

    // 1. Dense oversampling along each centripetal Catmull-Rom spline segment.
    let seg_count = if closed_loop { m } else { m - 1 };
    let mut dense: Vec<[f64; 2]> = Vec::new();

    for i in 0..seg_count {
        let p0 = if closed_loop {
            waypoints[(i + m - 1) % m]
        } else {
            waypoints[i.saturating_sub(1)]
        };
        let p1 = waypoints[i];
        let p2 = waypoints[(i + 1) % m];
        let p3 = if closed_loop {
            waypoints[(i + 2) % m]
        } else {
            waypoints[(i + 2).min(m - 1)]
        };

        let chord = ((p2[0] - p1[0]).hypot(p2[1] - p1[1])).max(1e-6);
        let sub = ((chord / (step_m * 0.25)).ceil() as usize).clamp(4, 200);
        for k in 0..sub {
            let u = (k as f64) / (sub as f64);
            dense.push(catmull_rom_centripetal(p0, p1, p2, p3, u));
        }
    }
    if closed_loop {
        dense.push(dense[0]);
    } else {
        dense.push(waypoints[m - 1]);
    }

    // 2. Cumulative arc length along the dense spline.
    let mut cum_s = Vec::with_capacity(dense.len());
    cum_s.push(0.0f64);
    for i in 1..dense.len() {
        let ds = (dense[i][0] - dense[i - 1][0]).hypot(dense[i][1] - dense[i - 1][1]);
        cum_s.push(cum_s[i - 1] + ds);
    }
    let total_len = *cum_s.last().unwrap_or(&0.0);
    if total_len <= 0.0 {
        return Err(LapSimError::InvalidTrack(
            "zero-length waypoint spline".into(),
        ));
    }

    // 3. Uniform arc-length resampling at `step_m`.
    let n_segs = (total_len / step_m).round().max(16.0) as usize;
    let ds = total_len / (n_segs as f64);
    let mut uniform_xy = Vec::with_capacity(n_segs + 1);
    let mut cursor = 0usize;
    for k in 0..=n_segs {
        let target_s = if k == n_segs {
            total_len
        } else {
            (k as f64) * ds
        };
        while cursor + 1 < cum_s.len() - 1 && cum_s[cursor + 1] < target_s {
            cursor += 1;
        }
        let s0 = cum_s[cursor];
        let s1 = cum_s[cursor + 1];
        let alpha = if (s1 - s0).abs() < 1e-12 {
            0.0
        } else {
            ((target_s - s0) / (s1 - s0)).clamp(0.0, 1.0)
        };
        let x = dense[cursor][0] + alpha * (dense[cursor + 1][0] - dense[cursor][0]);
        let y = dense[cursor][1] + alpha * (dense[cursor + 1][1] - dense[cursor][1]);
        uniform_xy.push([x, y]);
    }

    // 4. Compute signed curvature via central finite differences in arc length:
    //    kappa = (x' y'' - y' x'') / (x'^2 + y'^2)^(3/2)
    let mut raw_kappa = vec![0.0f64; n_segs];
    for i in 0..n_segs {
        let (prev, next) = if closed_loop {
            ((i + n_segs - 1) % n_segs, (i + 1) % n_segs)
        } else {
            (i.saturating_sub(1), (i + 1).min(n_segs))
        };
        let p_prev = uniform_xy[prev];
        let p_cur = uniform_xy[i];
        let p_next = uniform_xy[next];

        let dx = (p_next[0] - p_prev[0]) / (2.0 * ds);
        let dy = (p_next[1] - p_prev[1]) / (2.0 * ds);
        let ddx = (p_next[0] - 2.0 * p_cur[0] + p_prev[0]) / (ds * ds);
        let ddy = (p_next[1] - 2.0 * p_cur[1] + p_prev[1]) / (ds * ds);

        let denom = (dx * dx + dy * dy).powf(1.5);
        raw_kappa[i] = if denom > 1e-9 {
            (dx * ddy - dy * ddx) / denom
        } else {
            0.0
        };
    }

    // 5. Symmetric Gaussian smoothing over curvature to filter discrete GPS vertex jitter.
    let smooth_kappa = if smoothing_window_m > ds {
        let sigma = (smoothing_window_m / ds) * 0.5;
        let radius = (3.0 * sigma).ceil() as usize;
        let mut weights = Vec::with_capacity(2 * radius + 1);
        let mut wsum = 0.0;
        for d in -(radius as isize)..=(radius as isize) {
            let w = (-0.5 * ((d as f64) / sigma).powi(2)).exp();
            weights.push(w);
            wsum += w;
        }
        for w in &mut weights {
            *w /= wsum;
        }

        let mut out = vec![0.0f64; n_segs];
        for (i, slot) in out.iter_mut().enumerate() {
            let mut acc = 0.0;
            for (wi, d) in (-(radius as isize)..=(radius as isize)).enumerate() {
                let idx = if closed_loop {
                    ((i as isize + d).rem_euclid(n_segs as isize)) as usize
                } else {
                    (i as isize + d).clamp(0, (n_segs - 1) as isize) as usize
                };
                acc += weights[wi] * raw_kappa[idx];
            }
            *slot = acc;
        }
        out
    } else {
        raw_kappa
    };

    let mut samples = Vec::with_capacity(n_segs + 1);
    for i in 0..n_segs {
        let mut k = smooth_kappa[i];
        if let Some(cap) = max_curvature {
            k = k.clamp(-cap, cap);
        }
        samples.push(TrackSample {
            s_m: (i as f64) * ds,
            x_m: uniform_xy[i][0],
            y_m: uniform_xy[i][1],
            kappa_1_per_m: k,
            banking_rad: 0.0,
            grade_rad: 0.0,
        });
    }
    let last_k = if closed_loop {
        samples[0].kappa_1_per_m
    } else {
        samples[n_segs - 1].kappa_1_per_m
    };
    samples.push(TrackSample {
        s_m: total_len,
        x_m: uniform_xy[n_segs][0],
        y_m: uniform_xy[n_segs][1],
        kappa_1_per_m: last_k,
        banking_rad: 0.0,
        grade_rad: 0.0,
    });

    Ok(samples)
}

/// Evaluate centripetal Catmull-Rom spline (`alpha = 0.5`) between `p1` and `p2` at `u ∈ [0, 1]`.
fn catmull_rom_centripetal(
    p0: [f64; 2],
    p1: [f64; 2],
    p2: [f64; 2],
    p3: [f64; 2],
    u: f64,
) -> [f64; 2] {
    let dt = |a: [f64; 2], b: [f64; 2]| -> f64 {
        let d = (b[0] - a[0]).hypot(b[1] - a[1]);
        d.sqrt().max(1e-6)
    };
    let t0 = 0.0;
    let t1 = t0 + dt(p0, p1);
    let t2 = t1 + dt(p1, p2);
    let t3 = t2 + dt(p2, p3);
    let t = t1 + u * (t2 - t1);

    let lerp2 = |a: [f64; 2], b: [f64; 2], ta: f64, tb: f64| -> [f64; 2] {
        let w = (t - ta) / (tb - ta);
        [a[0] + w * (b[0] - a[0]), a[1] + w * (b[1] - a[1])]
    };

    let a1 = lerp2(p0, p1, t0, t1);
    let a2 = lerp2(p1, p2, t1, t2);
    let a3 = lerp2(p2, p3, t2, t3);
    let b1 = lerp2(a1, a2, t0, t2);
    let b2 = lerp2(a2, a3, t1, t3);
    lerp2(b1, b2, t1, t2)
}

fn discretize_segments(
    segments: &[TrackSegment],
    step_m: f64,
    closed_loop: bool,
) -> Result<Vec<TrackSample>> {
    let mut samples = Vec::new();
    let mut s = 0.0f64;
    let mut x = 0.0f64;
    let mut y = 0.0f64;
    let mut heading = 0.0f64;

    for seg in segments {
        match seg {
            TrackSegment::Straight {
                length_m,
                grade_pct,
            } => {
                if *length_m <= 0.0 {
                    return Err(LapSimError::InvalidTrack(
                        "straight length_m must be positive".into(),
                    ));
                }
                let grade_rad = (*grade_pct / 100.0).atan();
                let n = (*length_m / step_m).ceil().max(1.0) as usize;
                let ds = *length_m / (n as f64);
                for _ in 0..n {
                    samples.push(TrackSample {
                        s_m: s,
                        x_m: x,
                        y_m: y,
                        kappa_1_per_m: 0.0,
                        banking_rad: 0.0,
                        grade_rad,
                    });
                    x += ds * heading.cos();
                    y += ds * heading.sin();
                    s += ds;
                }
            }
            TrackSegment::Corner {
                radius_m,
                arc_deg,
                direction,
                banking_deg,
                grade_pct,
            } => {
                if *radius_m <= 0.0 || *arc_deg <= 0.0 {
                    return Err(LapSimError::InvalidTrack(
                        "corner radius_m and arc_deg must be positive".into(),
                    ));
                }
                let arc_len = *radius_m * arc_deg.to_radians();
                let sign = if direction.eq_ignore_ascii_case("left") {
                    1.0
                } else {
                    -1.0
                };
                let kappa = sign / *radius_m;
                let banking_rad = banking_deg.to_radians();
                let grade_rad = (*grade_pct / 100.0).atan();
                let n = (arc_len / step_m).ceil().max(1.0) as usize;
                let ds = arc_len / (n as f64);
                let dtheta = ds * kappa;
                for _ in 0..n {
                    samples.push(TrackSample {
                        s_m: s,
                        x_m: x,
                        y_m: y,
                        kappa_1_per_m: kappa,
                        banking_rad,
                        grade_rad,
                    });
                    let mid_h = heading + 0.5 * dtheta;
                    x += ds * mid_h.cos();
                    y += ds * mid_h.sin();
                    heading += dtheta;
                    s += ds;
                }
            }
        }
    }

    let last_kappa = if closed_loop {
        samples.first().map(|p| p.kappa_1_per_m).unwrap_or(0.0)
    } else {
        samples.last().map(|p| p.kappa_1_per_m).unwrap_or(0.0)
    };
    let last_bank = samples.last().map(|p| p.banking_rad).unwrap_or(0.0);
    let last_grade = samples.last().map(|p| p.grade_rad).unwrap_or(0.0);
    samples.push(TrackSample {
        s_m: s,
        x_m: x,
        y_m: y,
        kappa_1_per_m: last_kappa,
        banking_rad: last_bank,
        grade_rad: last_grade,
    });

    Ok(samples)
}

/// Built-in circuit JSON assets embedded directly in the binary for 100% determinism.
pub fn builtin_track(name: &str) -> Result<Track> {
    let key = name.trim().to_ascii_lowercase();
    let json = match key.as_str() {
        "fsae_skidpad" => include_str!("../../../assets/tracks/fsae_skidpad.json"),
        "fsae_accel" | "fsae_accel_75m" => {
            include_str!("../../../assets/tracks/fsae_accel_75m.json")
        }
        "fsae_autocross" => include_str!("../../../assets/tracks/fsae_autocross.json"),
        "fsae_endurance" => include_str!("../../../assets/tracks/fsae_endurance.json"),
        "monza" => include_str!("../../../assets/tracks/monza.json"),
        "spa" => include_str!("../../../assets/tracks/spa.json"),
        "monaco" => include_str!("../../../assets/tracks/monaco.json"),
        _ => return Err(LapSimError::UnknownCircuit(name.to_string())),
    };
    Track::from_json(json)
}

pub fn builtin_track_names() -> &'static [&'static str] {
    &[
        "fsae_skidpad",
        "fsae_accel_75m",
        "fsae_autocross",
        "fsae_endurance",
        "monza",
        "spa",
        "monaco",
    ]
}
