use std::f64::consts::{PI, TAU};

pub(in crate::design_mesh) fn box_mesh(
    sx: f64,
    sy: f64,
    sz: f64,
    centered: bool,
) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let (x0, x1) = if centered {
        (-sx * 0.5, sx * 0.5)
    } else {
        (0.0, sx)
    };
    let (y0, y1) = if centered {
        (-sy * 0.5, sy * 0.5)
    } else {
        (0.0, sy)
    };
    let (z0, z1) = if centered {
        (-sz * 0.5, sz * 0.5)
    } else {
        (0.0, sz)
    };
    let verts = vec![
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    let tris = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ];
    (verts, tris)
}

pub(in crate::design_mesh) fn cone_mesh(
    r1: f64,
    r2: f64,
    height: f64,
    segments: usize,
    centered: bool,
) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let seg = segments.max(6);
    let (z0, z1) = if centered {
        (-height * 0.5, height * 0.5)
    } else {
        (0.0, height)
    };
    let mut verts = Vec::with_capacity(seg * 2 + 2);
    let mut tris = Vec::with_capacity(seg * 4);
    for i in 0..seg {
        let a = TAU * (i as f64) / (seg as f64);
        let (s, c) = a.sin_cos();
        verts.push([r1 * c, r1 * s, z0]);
    }
    for i in 0..seg {
        let a = TAU * (i as f64) / (seg as f64);
        let (s, c) = a.sin_cos();
        verts.push([r2 * c, r2 * s, z1]);
    }
    let b_center = verts.len() as u32;
    verts.push([0.0, 0.0, z0]);
    let t_center = verts.len() as u32;
    verts.push([0.0, 0.0, z1]);
    for i in 0..seg {
        let next = (i + 1) % seg;
        let (b0, b1) = (i as u32, next as u32);
        let (t0, t1) = ((seg + i) as u32, (seg + next) as u32);
        if r1 > 0.0 || r2 > 0.0 {
            if r1 > 0.0 {
                tris.push([b0, b1, t1]);
                tris.push([b_center, b1, b0]);
            }
            if r2 > 0.0 {
                tris.push([b0, t1, t0]);
                tris.push([t_center, t0, t1]);
            }
        }
    }
    (verts, tris)
}

pub(in crate::design_mesh) fn cylinder_mesh(
    radius: f64,
    height: f64,
    segments: usize,
    centered: bool,
) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    cone_mesh(radius, radius, height, segments, centered)
}

pub(in crate::design_mesh) fn sphere_mesh(
    radius: f64,
    rings: usize,
    segments: usize,
) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let r_cnt = rings.max(4);
    let s_cnt = segments.max(6);
    let mut verts = Vec::with_capacity((r_cnt - 1) * s_cnt + 2);
    let south = 0u32;
    verts.push([0.0, 0.0, -radius]);
    for r in 1..r_cnt {
        let phi = -PI * 0.5 + PI * (r as f64) / (r_cnt as f64);
        let (sp, cp) = phi.sin_cos();
        for s in 0..s_cnt {
            let theta = TAU * (s as f64) / (s_cnt as f64);
            let (st, ct) = theta.sin_cos();
            verts.push([radius * cp * ct, radius * cp * st, radius * sp]);
        }
    }
    let north = verts.len() as u32;
    verts.push([0.0, 0.0, radius]);
    let mut tris = Vec::with_capacity(2 * s_cnt * (r_cnt - 1));
    for s in 0..s_cnt {
        let next = (s + 1) % s_cnt;
        tris.push([south, (1 + next) as u32, (1 + s) as u32]);
    }
    for r in 0..r_cnt - 2 {
        let row0 = 1 + r * s_cnt;
        let row1 = row0 + s_cnt;
        for s in 0..s_cnt {
            let next = (s + 1) % s_cnt;
            let (a, b) = ((row0 + s) as u32, (row0 + next) as u32);
            let (c, d) = ((row1 + next) as u32, (row1 + s) as u32);
            tris.push([a, b, c]);
            tris.push([a, c, d]);
        }
    }
    let top_row = 1 + (r_cnt - 2) * s_cnt;
    for s in 0..s_cnt {
        let next = (s + 1) % s_cnt;
        tris.push([north, (top_row + s) as u32, (top_row + next) as u32]);
    }
    (verts, tris)
}

pub(in crate::design_mesh) fn torus_mesh(
    major: f64,
    minor: f64,
    major_seg: usize,
    minor_seg: usize,
) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let maj = major_seg.max(8);
    let min = minor_seg.max(6);
    let mut verts = Vec::with_capacity(maj * min);
    for i in 0..maj {
        let u = TAU * (i as f64) / (maj as f64);
        let (su, cu) = u.sin_cos();
        for j in 0..min {
            let v = TAU * (j as f64) / (min as f64);
            let (sv, cv) = v.sin_cos();
            let ring = major + minor * cv;
            verts.push([ring * cu, ring * su, minor * sv]);
        }
    }
    let mut tris = Vec::with_capacity(maj * min * 2);
    for i in 0..maj {
        let ni = (i + 1) % maj;
        for j in 0..min {
            let nj = (j + 1) % min;
            let a = (i * min + j) as u32;
            let b = (ni * min + j) as u32;
            let c = (ni * min + nj) as u32;
            let d = (i * min + nj) as u32;
            tris.push([a, b, c]);
            tris.push([a, c, d]);
        }
    }
    (verts, tris)
}

pub(in crate::design_mesh) fn plane_mesh(
    width: f64,
    height: f64,
    sub_w: usize,
    sub_h: usize,
) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let nx = sub_w.max(1);
    let nz = sub_h.max(1);
    let mut verts = Vec::with_capacity((nx + 1) * (nz + 1));
    for j in 0..=nz {
        let z = -height * 0.5 + height * (j as f64) / (nz as f64);
        for i in 0..=nx {
            let x = -width * 0.5 + width * (i as f64) / (nx as f64);
            verts.push([x, 0.0, z]);
        }
    }
    let stride = nx + 1;
    let mut tris = Vec::with_capacity(nx * nz * 2);
    for j in 0..nz {
        for i in 0..nx {
            let a = (j * stride + i) as u32;
            let b = a + 1;
            let c = a + stride as u32 + 1;
            let d = a + stride as u32;
            tris.push([a, d, c]);
            tris.push([a, c, b]);
        }
    }
    (verts, tris)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primitive_generators_produce_expected_counts() {
        let (bv, bt) = box_mesh(2.0, 3.0, 4.0, true);
        assert_eq!((bv.len(), bt.len()), (8, 12));
        let (cv, ct) = cylinder_mesh(1.0, 2.0, 16, true);
        assert_eq!((cv.len(), ct.len()), (34, 64));
        let (sv, st) = sphere_mesh(1.0, 8, 12);
        assert_eq!((sv.len(), st.len()), (86, 168));
        let (tv, tt) = torus_mesh(2.0, 0.5, 16, 10);
        assert_eq!((tv.len(), tt.len()), (160, 320));
        let (pv, pt) = plane_mesh(2.0, 2.0, 2, 3);
        assert_eq!((pv.len(), pt.len()), (12, 12));
    }
}
