use std::f64::consts::{PI, TAU};

use super::super::geom::{
    cross3, dot3, normalize3, sphere_mesh, sub3, torus_mesh, triangulate_ring,
    triangulate_with_holes,
};
use super::super::Result;
use super::sab_tokenizer::Record;

const ARC_SEGMENTS: usize = 24;
const TORUS_MINOR_SEG: usize = 16;
const SPHERE_RINGS: usize = 12;

pub(super) type FaceMesh = (Vec<[f64; 3]>, Vec<[usize; 3]>, Vec<[f64; 3]>);

pub(super) fn tessellate_plane(
    surf: &Record,
    loops: &[Vec<[f64; 3]>],
    reversed: bool,
) -> Result<FaceMesh> {
    if loops.is_empty() {
        return Ok((Vec::new(), Vec::new(), Vec::new()));
    }
    let vecs = surf.vec3s()?;
    let normal = normalize3(vecs.get(1).copied().ok_or("plane-surface missing normal")?)
        .ok_or("plane-surface has degenerate normal")?;
    let target = if reversed { neg3(normal) } else { normal };
    let (u, v) = ortho_basis(normal);
    let mut ranked: Vec<(f64, &Vec<[f64; 3]>)> = loops
        .iter()
        .map(|lp| (ring_area_2d(lp, u, v), lp))
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let outer = ranked[0].1;
    let holes: Vec<Vec<[f64; 3]>> = ranked[1..].iter().map(|(_, lp)| (*lp).clone()).collect();
    let (verts, tris) = triangulate_with_holes(outer, &holes, Some(target))
        .unwrap_or_else(|_| (outer.clone(), triangulate_ring(outer).unwrap_or_default()));
    let len = tris.len();
    Ok((verts, tris, vec![target; len]))
}

pub(super) fn tessellate_cone(
    surf: &Record,
    loops: &[Vec<[f64; 3]>],
    reversed: bool,
) -> Result<FaceMesh> {
    let vecs = surf.vec3s()?;
    if vecs.len() < 3 {
        return Err("cone-surface missing root, axis, or major vector".into());
    }
    let (root, major) = (vecs[0], vecs[2]);
    let axis = normalize3(vecs[1]).ok_or("cone-surface degenerate axis")?;
    let r0 = dot3(major, major).sqrt();
    let u_dir = normalize3(major).ok_or("cone-surface degenerate major axis")?;
    let v_dir = cross3(axis, u_dir);
    let fs = surf.finite_floats()?;
    let ratio = fs.first().copied().unwrap_or(1.0);
    let sin_a = fs.get(1).copied().unwrap_or(0.0);
    let cos_a = fs.get(2).copied().unwrap_or(1.0);
    if ratio <= 0.0 || cos_a.abs() <= 1e-12 {
        return Err("invalid cone-surface parameters".into());
    }
    let tan_a = sin_a / cos_a;
    let (mut h_min, mut h_max, mut angles) = (f64::INFINITY, f64::NEG_INFINITY, Vec::new());
    for p in loops.iter().flatten() {
        let d = sub3(*p, root);
        let h = dot3(d, axis);
        h_min = h_min.min(h);
        h_max = h_max.max(h);
        let (x, y) = (dot3(d, u_dir), dot3(d, v_dir) / ratio);
        if x.hypot(y) > 1e-9 {
            angles.push(y.atan2(x));
        }
    }
    if !h_min.is_finite() || (h_max - h_min).abs() <= 1e-9 {
        return Ok((Vec::new(), Vec::new(), Vec::new()));
    }
    let (t0, t1, full) = angular_span(&angles);
    let segs = if full {
        ARC_SEGMENTS
    } else {
        ((t1 - t0) / (TAU / ARC_SEGMENTS as f64))
            .ceil()
            .clamp(2.0, ARC_SEGMENTS as f64) as usize
    };
    let (rb, rt) = ((r0 + h_min * tan_a).max(0.0), (r0 + h_max * tan_a).max(0.0));
    let (mut verts, mut norms) = (
        Vec::with_capacity((segs + 1) * 2),
        Vec::with_capacity(segs + 1),
    );
    for i in 0..=segs {
        let th = if full {
            TAU * (i % segs) as f64 / segs as f64
        } else {
            t0 + (t1 - t0) * i as f64 / segs as f64
        };
        let (s, c) = th.sin_cos();
        let rad = lin3(u_dir, c, v_dir, ratio * s);
        let n = normalize3(rad).unwrap_or(u_dir);
        verts.push(lin3(add3(root, scale3(axis, h_min)), 1.0, rad, rb));
        verts.push(lin3(add3(root, scale3(axis, h_max)), 1.0, rad, rt));
        norms.push(if reversed { neg3(n) } else { n });
    }
    let (mut tris, mut exp) = (Vec::new(), Vec::new());
    for (i, &norm) in norms.iter().enumerate().take(segs) {
        let (b0, t0i, b1, t1i) = (i * 2, i * 2 + 1, (i + 1) * 2, (i + 1) * 2 + 1);
        if rb > 1e-9 {
            tris.push([b0, b1, t1i]);
            exp.push(norm);
        }
        if rt > 1e-9 {
            tris.push([b0, t1i, t0i]);
            exp.push(norm);
        }
    }
    Ok((verts, tris, exp))
}

pub(super) fn tessellate_sphere(surf: &Record, reversed: bool) -> Result<FaceMesh> {
    let center = surf
        .vec3s()?
        .first()
        .copied()
        .ok_or("sphere-surface missing center")?;
    let radius = surf
        .finite_floats()?
        .first()
        .copied()
        .ok_or("sphere-surface missing radius")?;
    if radius <= 0.0 {
        return Err("sphere-surface radius must be positive".into());
    }
    let (lv, lt) = sphere_mesh(radius, SPHERE_RINGS, ARC_SEGMENTS);
    let verts: Vec<[f64; 3]> = lv.into_iter().map(|p| add3(p, center)).collect();
    let tris: Vec<[usize; 3]> = lt.into_iter().map(|t| t.map(|i| i as usize)).collect();
    let exp = tris
        .iter()
        .map(|&t| {
            orient(
                normalize3(sub3(tri_mid(&verts, t), center)).unwrap_or([0.0, 0.0, 1.0]),
                reversed,
            )
        })
        .collect();
    Ok((verts, tris, exp))
}

pub(super) fn tessellate_torus(surf: &Record, reversed: bool) -> Result<FaceMesh> {
    let vecs = surf.vec3s()?;
    let center = vecs
        .first()
        .copied()
        .ok_or("torus-surface missing center")?;
    let axis = vecs
        .get(1)
        .copied()
        .and_then(normalize3)
        .unwrap_or([0.0, 0.0, 1.0]);
    let fs = surf.finite_floats()?;
    if fs.len() < 2 || fs[0] <= 0.0 || fs[1] <= 0.0 {
        return Err("torus-surface missing or invalid radii".into());
    }
    let (u, v) = ortho_basis(axis);
    let (lv, lt) = torus_mesh(fs[0], fs[1], ARC_SEGMENTS, TORUS_MINOR_SEG);
    let verts: Vec<[f64; 3]> = lv
        .into_iter()
        .map(|p| add3(center, add3(lin3(u, p[0], v, p[1]), scale3(axis, p[2]))))
        .collect();
    let tris: Vec<[usize; 3]> = lt.into_iter().map(|t| t.map(|i| i as usize)).collect();
    let exp = tris
        .iter()
        .map(|&t| {
            let mid = tri_mid(&verts, t);
            let d = sub3(mid, center);
            let radial = normalize3(sub3(d, scale3(axis, dot3(d, axis)))).unwrap_or(u);
            let ring_pt = add3(center, scale3(radial, fs[0]));
            orient(normalize3(sub3(mid, ring_pt)).unwrap_or(axis), reversed)
        })
        .collect();
    Ok((verts, tris, exp))
}

pub(super) fn tessellate_fallback(loops: &[Vec<[f64; 3]>], reversed: bool) -> FaceMesh {
    let Some(outer) = loops.first() else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    let tris = triangulate_ring(outer).unwrap_or_default();
    let exp = tris
        .iter()
        .map(|&t| {
            orient(
                normalize3(tri_normal(outer, t)).unwrap_or([0.0, 0.0, 1.0]),
                reversed,
            )
        })
        .collect();
    (outer.clone(), tris, exp)
}

pub(super) fn sample_ellipse(
    curve: &Record,
    p0: Option<[f64; 3]>,
    p1: Option<[f64; 3]>,
    forward: bool,
    pts: &mut Vec<[f64; 3]>,
) -> Result<()> {
    let vecs = curve.vec3s()?;
    if vecs.len() < 3 {
        return Err("ellipse-curve missing center, normal, or major vector".into());
    }
    let (center, major) = (vecs[0], vecs[2]);
    let n = normalize3(vecs[1]).ok_or("ellipse-curve degenerate normal")?;
    let u = normalize3(major).ok_or("ellipse-curve degenerate major axis")?;
    let v = cross3(n, u);
    let maj = dot3(major, major).sqrt();
    let ratio = curve.finite_floats()?.first().copied().unwrap_or(1.0);
    if ratio <= 0.0 {
        return Err("ellipse-curve ratio must be positive".into());
    }
    let min = maj * ratio;
    let closed = matches!((p0, p1), (Some(a), Some(b)) if dist3(a, b) <= 1e-9)
        || p0.is_none()
        || p1.is_none();
    let angle = |p: [f64; 3]| {
        let d = sub3(p, center);
        (dot3(d, v) / min).atan2(dot3(d, u) / maj)
    };
    let t0 = p0.map(angle).unwrap_or(0.0);
    let (dt, steps) = if closed {
        (if forward { TAU } else { -TAU }, ARC_SEGMENTS)
    } else {
        let mut d = angle(p1.unwrap()) - t0;
        if forward {
            while d <= 0.0 {
                d += TAU;
            }
        } else {
            while d >= 0.0 {
                d -= TAU;
            }
        }
        let s = ((d.abs() / (TAU / ARC_SEGMENTS as f64)).ceil() as usize).clamp(2, ARC_SEGMENTS);
        (d, s)
    };
    for i in 0..=steps {
        if closed && i == steps {
            break;
        }
        let (s, c) = (t0 + dt * (i as f64 / steps as f64)).sin_cos();
        push_distinct(pts, add3(center, lin3(u, maj * c, v, min * s)));
    }
    Ok(())
}

fn angular_span(angles: &[f64]) -> (f64, f64, bool) {
    if angles.len() < 3 {
        return (0.0, TAU, true);
    }
    let mut sorted = angles.to_vec();
    sorted.sort_by(f64::total_cmp);
    let (mut max_gap, mut gap_end) = (TAU - (sorted[sorted.len() - 1] - sorted[0]), sorted[0]);
    for w in sorted.windows(2) {
        if w[1] - w[0] > max_gap {
            max_gap = w[1] - w[0];
            gap_end = w[1];
        }
    }
    let span = TAU - max_gap;
    if max_gap < PI * 0.5 || span >= TAU - 0.15 {
        (0.0, TAU, true)
    } else {
        (gap_end, gap_end + span, false)
    }
}

fn ring_area_2d(lp: &[[f64; 3]], u: [f64; 3], v: [f64; 3]) -> f64 {
    let o = lp[0];
    lp.iter()
        .zip(lp.iter().cycle().skip(1))
        .map(|(a, b)| {
            let (da, db) = (sub3(*a, o), sub3(*b, o));
            dot3(da, u) * dot3(db, v) - dot3(db, u) * dot3(da, v)
        })
        .sum::<f64>()
        .abs()
        * 0.5
}

fn ortho_basis(n: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let helper = if n[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = normalize3(cross3(helper, n)).unwrap_or([1.0, 0.0, 0.0]);
    (u, cross3(n, u))
}

pub(super) fn tri_normal(verts: &[[f64; 3]], [a, b, c]: [usize; 3]) -> [f64; 3] {
    cross3(sub3(verts[b], verts[a]), sub3(verts[c], verts[a]))
}

fn tri_mid(verts: &[[f64; 3]], [a, b, c]: [usize; 3]) -> [f64; 3] {
    scale3(add3(add3(verts[a], verts[b]), verts[c]), 1.0 / 3.0)
}

pub(super) fn push_distinct(pts: &mut Vec<[f64; 3]>, p: [f64; 3]) {
    if pts.last().is_none_or(|&prev| dist3(prev, p) > 1e-10) {
        pts.push(p);
    }
}

fn orient(n: [f64; 3], reversed: bool) -> [f64; 3] {
    if reversed {
        neg3(n)
    } else {
        n
    }
}

fn scale3(v: [f64; 3], s: f64) -> [f64; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}
fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn lin3(a: [f64; 3], sa: f64, b: [f64; 3], sb: f64) -> [f64; 3] {
    add3(scale3(a, sa), scale3(b, sb))
}
fn neg3(v: [f64; 3]) -> [f64; 3] {
    [-v[0], -v[1], -v[2]]
}
pub(super) fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = sub3(a, b);
    dot3(d, d).sqrt()
}
