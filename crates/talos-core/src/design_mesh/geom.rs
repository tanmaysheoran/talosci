use super::Result;

pub(super) mod primitives;
pub(super) mod triangulate;

pub(super) use primitives::{
    box_mesh, cone_mesh, cylinder_mesh, plane_mesh, sphere_mesh, torus_mesh,
};
pub(super) use triangulate::{triangulate_ring, triangulate_with_holes};

pub(super) type Mat4 = [[f64; 4]; 4];

pub(super) const IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

pub(super) fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(super) fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn normalize3(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = dot3(v, v).sqrt();
    if !len.is_finite() || len <= 1e-12 {
        return None;
    }
    Some([v[0] / len, v[1] / len, v[2] / len])
}

pub(super) fn mul(a: Mat4, b: Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] = (0..4).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    out
}

pub(super) fn apply(m: Mat4, p: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
    ]
}

pub(super) fn det3(m: &Mat4) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

pub(super) fn from_translation_quat(t: [f64; 3], q: [f64; 4]) -> Mat4 {
    let [qx, qy, qz, qw] = q;
    let norm = (qx * qx + qy * qy + qz * qz + qw * qw).sqrt();
    if !norm.is_finite() || norm <= 1e-12 {
        return [
            [1.0, 0.0, 0.0, t[0]],
            [0.0, 1.0, 0.0, t[1]],
            [0.0, 0.0, 1.0, t[2]],
            [0.0, 0.0, 0.0, 1.0],
        ];
    }
    let (x, y, z, w) = (qx / norm, qy / norm, qz / norm, qw / norm);
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    [
        [
            1.0 - 2.0 * (yy + zz),
            2.0 * (xy - wz),
            2.0 * (xz + wy),
            t[0],
        ],
        [
            2.0 * (xy + wz),
            1.0 - 2.0 * (xx + zz),
            2.0 * (yz - wx),
            t[1],
        ],
        [
            2.0 * (xz - wy),
            2.0 * (yz + wx),
            1.0 - 2.0 * (xx + yy),
            t[2],
        ],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn rot_axis(axis: u8, angle: f64) -> Mat4 {
    let (s, c) = angle.sin_cos();
    match axis {
        0 => [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, c, -s, 0.0],
            [0.0, s, c, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        1 => [
            [c, 0.0, s, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [-s, 0.0, c, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        _ => [
            [c, -s, 0.0, 0.0],
            [s, c, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    }
}

pub(super) fn from_trs(t: [f64; 3], rot_rad: [f64; 3], order: u8, s: [f64; 3]) -> Mat4 {
    let seq = match order {
        1 => [1u8, 2, 0],
        2 => [2, 0, 1],
        3 => [0, 2, 1],
        4 => [1, 0, 2],
        5 => [2, 1, 0],
        _ => [0, 1, 2],
    };
    let mut r = IDENTITY;
    for &axis in seq.iter().rev() {
        r = mul(r, rot_axis(axis, rot_rad[usize::from(axis)]));
    }
    let scale = [
        [s[0], 0.0, 0.0, 0.0],
        [0.0, s[1], 0.0, 0.0],
        [0.0, 0.0, s[2], 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let tr = [
        [1.0, 0.0, 0.0, t[0]],
        [0.0, 1.0, 0.0, t[1]],
        [0.0, 0.0, 1.0, t[2]],
        [0.0, 0.0, 0.0, 1.0],
    ];
    mul(tr, mul(r, scale))
}

pub(super) fn invert_rigid_or_affine(m: Mat4) -> Option<Mat4> {
    let det = det3(&m);
    if !det.is_finite() || det.abs() <= 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let r = [
        [
            (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * inv_det,
            (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * inv_det,
            (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * inv_det,
        ],
        [
            (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * inv_det,
            (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * inv_det,
            (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * inv_det,
        ],
        [
            (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * inv_det,
            (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * inv_det,
            (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * inv_det,
        ],
    ];
    let t = [m[0][3], m[1][3], m[2][3]];
    Some([
        [
            r[0][0],
            r[0][1],
            r[0][2],
            -(r[0][0] * t[0] + r[0][1] * t[1] + r[0][2] * t[2]),
        ],
        [
            r[1][0],
            r[1][1],
            r[1][2],
            -(r[1][0] * t[0] + r[1][1] * t[1] + r[1][2] * t[2]),
        ],
        [
            r[2][0],
            r[2][1],
            r[2][2],
            -(r[2][0] * t[0] + r[2][1] * t[1] + r[2][2] * t[2]),
        ],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

pub(super) fn linear_to_srgb(v: f32) -> f32 {
    let clamped = if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if clamped <= 0.003_130_8 {
        clamped * 12.92
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quaternion_and_matrix_inversion_preserve_coordinates() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let m = from_translation_quat([1.0, 2.0, 3.0], [0.0, 0.0, s, s]);
        let p = apply(m, [1.0, 0.0, 0.0]);
        assert!((p[0] - 1.0).abs() < 1e-9);
        assert!((p[1] - 3.0).abs() < 1e-9);
        assert!((p[2] - 3.0).abs() < 1e-9);
        let inv = invert_rigid_or_affine(m).unwrap();
        let back = apply(inv, p);
        assert!((back[0] - 1.0).abs() < 1e-9);
        assert!(back[1].abs() < 1e-9);
        assert!(back[2].abs() < 1e-9);
    }
}
