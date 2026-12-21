#[inline]
pub(super) fn point_aabb_dist_sq(p: [f32; 3], bmin: [f32; 3], bmax: [f32; 3]) -> f32 {
    let mut d2 = 0.0f32;
    for a in 0..3 {
        if p[a] < bmin[a] {
            let d = bmin[a] - p[a];
            d2 += d * d;
        } else if p[a] > bmax[a] {
            let d = p[a] - bmax[a];
            d2 += d * d;
        }
    }
    d2
}

pub(super) fn min_dist_sq_point_to_tris(p: [f32; 3], tris: &[[[f32; 3]; 3]]) -> f32 {
    let mut best = f32::INFINITY;
    for t in tris {
        let d2 = point_triangle_dist_sq(p, t[0], t[1], t[2]);
        if d2 < best {
            best = d2;
            if best == 0.0 {
                break;
            }
        }
    }
    best
}

pub(super) fn min_dist_point_to_tris(p: [f32; 3], tris: &[[[f32; 3]; 3]]) -> f32 {
    let d2 = min_dist_sq_point_to_tris(p, tris);
    if d2.is_finite() {
        d2.sqrt()
    } else {
        0.0
    }
}

/// Exact closest-point squared distance from point `p` to triangle `(a, b, c)`
/// (Ericson, Real-Time Collision Detection §5.1.5).
#[inline]
pub(super) fn point_triangle_dist_sq(p: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return dist_sq(p, a);
    }

    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return dist_sq(p, b);
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return dist_sq(p, add_scaled(a, ab, v));
    }

    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return dist_sq(p, c);
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return dist_sq(p, add_scaled(a, ac, w));
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return dist_sq(p, add_scaled(b, sub(c, b), w));
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let closest = [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ];
    dist_sq(p, closest)
}

#[inline]
pub(super) fn sub(u: [f32; 3], v: [f32; 3]) -> [f32; 3] {
    [u[0] - v[0], u[1] - v[1], u[2] - v[2]]
}

#[inline]
pub(super) fn dot(u: [f32; 3], v: [f32; 3]) -> f32 {
    u[0] * v[0] + u[1] * v[1] + u[2] * v[2]
}

#[inline]
pub(super) fn dist_sq(u: [f32; 3], v: [f32; 3]) -> f32 {
    let d = sub(u, v);
    dot(d, d)
}

#[inline]
pub(super) fn add_scaled(a: [f32; 3], dir: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] + dir[0] * s, a[1] + dir[1] * s, a[2] + dir[2] * s]
}
