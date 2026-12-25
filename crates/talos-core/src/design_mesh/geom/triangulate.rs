use super::{cross3, dot3, normalize3, sub3, Result};

fn cross2(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn signed_area2(ring: &[[f64; 2]]) -> f64 {
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum::<f64>()
        * 0.5
}

fn newell_normal(points: &[[f64; 3]]) -> [f64; 3] {
    let mut normal = [0.0; 3];
    for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
        normal[0] += (a[1] - b[1]) * (a[2] + b[2]);
        normal[1] += (a[2] - b[2]) * (a[0] + b[0]);
        normal[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    normal
}

fn same2(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) <= 1e-12
}

fn point_in_triangle(p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2], dir: f64) -> bool {
    cross2(a, b, p) * dir >= -1e-12
        && cross2(b, c, p) * dir >= -1e-12
        && cross2(c, a, p) * dir >= -1e-12
}

fn ear_clip(flat: &[[f64; 2]]) -> Result<Vec<[usize; 3]>> {
    let area = signed_area2(flat);
    if !area.is_finite() || area.abs() <= 1e-12 {
        return Err("degenerate polygon ring".into());
    }
    let dir = area.signum();
    let mut active: Vec<usize> = Vec::with_capacity(flat.len());
    for i in 0..flat.len() {
        let prev = active.last().copied().map(|j| flat[j]);
        if prev.is_none_or(|p| !same2(p, flat[i])) {
            active.push(i);
        }
    }
    if active.len() > 1 && same2(flat[active[0]], flat[*active.last().unwrap()]) {
        active.pop();
    }
    if active.len() < 3 {
        return Err("polygon ring has fewer than three distinct vertices".into());
    }
    let mut out = Vec::with_capacity(active.len() - 2);
    let mut pass = 0usize;
    while active.len() > 3 {
        let n = active.len();
        let found = (0..n).find(|&i| {
            let (a, b, c) = (active[(i + n - 1) % n], active[i], active[(i + 1) % n]);
            if cross2(flat[a], flat[b], flat[c]) * dir <= 1e-12 {
                return false;
            }
            !active.iter().any(|&j| {
                j != a
                    && j != b
                    && j != c
                    && !same2(flat[j], flat[a])
                    && !same2(flat[j], flat[b])
                    && !same2(flat[j], flat[c])
                    && point_in_triangle(flat[j], flat[a], flat[b], flat[c], dir)
            })
        });
        if let Some(i) = found {
            let (a, b, c) = (active[(i + n - 1) % n], active[i], active[(i + 1) % n]);
            out.push([a, b, c]);
            active.remove(i);
            pass = 0;
        } else if pass == 0 {
            let mut removed = false;
            for i in 0..active.len() {
                let (a, b, c) = (active[(i + n - 1) % n], active[i], active[(i + 1) % n]);
                if cross2(flat[a], flat[b], flat[c]).abs() <= 1e-12 {
                    active.remove(i);
                    removed = true;
                    break;
                }
            }
            if !removed {
                return Err("cannot triangulate polygon ring".into());
            }
            pass = 1;
        } else {
            return Err("cannot triangulate polygon ring".into());
        }
    }
    if active.len() == 3 && cross2(flat[active[0]], flat[active[1]], flat[active[2]]).abs() > 1e-12
    {
        out.push([active[0], active[1], active[2]]);
    }
    if out.is_empty() {
        return Err("degenerate polygon after triangulation".into());
    }
    Ok(out)
}

pub(in crate::design_mesh) fn triangulate_ring(points: &[[f64; 3]]) -> Result<Vec<[usize; 3]>> {
    if points.len() < 3 {
        return Err("polygon ring requires at least three vertices".into());
    }
    if points.len() == 3 {
        return Ok(vec![[0, 1, 2]]);
    }
    let normal = newell_normal(points);
    let axis = (0..3)
        .max_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))
        .unwrap_or(2);
    if normal[axis].abs() <= 1e-12 {
        return Err("degenerate polygon ring".into());
    }
    let flat: Vec<[f64; 2]> = points
        .iter()
        .map(|p| [p[(axis + 1) % 3], p[(axis + 2) % 3]])
        .collect();
    ear_clip(&flat)
}

fn basis_for_normal(normal: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let helper = if normal[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = normalize3(cross3(helper, normal)).unwrap_or([1.0, 0.0, 0.0]);
    let v = cross3(normal, u);
    (u, v)
}

fn bridge_hole(flat: &[[f64; 2]], outer: &mut Vec<usize>, hole: &[usize]) -> Result<()> {
    let h_pos = (0..hole.len())
        .max_by(|&a, &b| flat[hole[a]][0].total_cmp(&flat[hole[b]][0]))
        .ok_or("empty hole ring")?;
    let h_idx = hole[h_pos];
    let hp = flat[h_idx];
    let mut best_x = f64::INFINITY;
    let mut hit_edge = None;
    let n = outer.len();
    for i in 0..n {
        let a = flat[outer[i]];
        let b = flat[outer[(i + 1) % n]];
        if (a[1] <= hp[1] && b[1] > hp[1]) || (b[1] <= hp[1] && a[1] > hp[1]) {
            let t = (hp[1] - a[1]) / (b[1] - a[1]);
            let ix = a[0] + t * (b[0] - a[0]);
            if ix >= hp[0] - 1e-12 && ix < best_x {
                best_x = ix;
                hit_edge = Some(i);
            }
        }
    }
    let Some(edge) = hit_edge else {
        return Err("hole lies outside the outer polygon ring".into());
    };
    let cand = if flat[outer[edge]][0] >= flat[outer[(edge + 1) % n]][0] {
        edge
    } else {
        (edge + 1) % n
    };
    let mut target = cand;
    let mut best_dist = f64::INFINITY;
    let rx = best_x;
    let cand_pt = flat[outer[cand]];
    for (i, &oi) in outer.iter().enumerate() {
        let p = flat[oi];
        if p[0] >= hp[0] - 1e-12
            && p[0] <= rx + 1e-12
            && point_in_triangle(
                p,
                hp,
                [rx, hp[1]],
                cand_pt,
                if cand_pt[1] >= hp[1] { 1.0 } else { -1.0 },
            )
        {
            let d = (p[0] - hp[0]).hypot(p[1] - hp[1]);
            if d < best_dist {
                best_dist = d;
                target = i;
            }
        }
    }
    let mut merged = Vec::with_capacity(outer.len() + hole.len() + 2);
    merged.extend_from_slice(&outer[..=target]);
    for k in 0..hole.len() {
        merged.push(hole[(h_pos + k) % hole.len()]);
    }
    merged.push(h_idx);
    merged.push(outer[target]);
    merged.extend_from_slice(&outer[target + 1..]);
    *outer = merged;
    Ok(())
}

pub(in crate::design_mesh) type TriMesh = (Vec<[f64; 3]>, Vec<[usize; 3]>);

pub(in crate::design_mesh) fn triangulate_with_holes(
    outer: &[[f64; 3]],
    holes: &[Vec<[f64; 3]>],
    normal_hint: Option<[f64; 3]>,
) -> Result<TriMesh> {
    if holes.is_empty() {
        let tris = triangulate_ring(outer)?;
        return Ok((outer.to_vec(), tris));
    }
    let n = normal_hint
        .and_then(normalize3)
        .or_else(|| normalize3(newell_normal(outer)))
        .ok_or("degenerate polygon normal")?;
    let (u, v) = basis_for_normal(n);
    let origin = outer.first().copied().ok_or("empty outer ring")?;
    let project = |p: &[f64; 3]| {
        let d = sub3(*p, origin);
        [dot3(d, u), dot3(d, v)]
    };
    let mut verts = outer.to_vec();
    let mut flat: Vec<[f64; 2]> = outer.iter().map(project).collect();
    let mut outer_idx: Vec<usize> = (0..outer.len()).collect();
    if signed_area2(&flat) < 0.0 {
        outer_idx.reverse();
    }
    let mut hole_loops: Vec<(f64, Vec<usize>)> = Vec::with_capacity(holes.len());
    for hole in holes {
        if hole.len() < 3 {
            continue;
        }
        let start = verts.len();
        let mut loop_idx = Vec::with_capacity(hole.len());
        let mut max_x = f64::NEG_INFINITY;
        for (k, p) in hole.iter().enumerate() {
            let f = project(p);
            max_x = max_x.max(f[0]);
            verts.push(*p);
            flat.push(f);
            loop_idx.push(start + k);
        }
        let hole_flat: Vec<[f64; 2]> = loop_idx.iter().map(|&i| flat[i]).collect();
        if signed_area2(&hole_flat) > 0.0 {
            loop_idx.reverse();
        }
        hole_loops.push((max_x, loop_idx));
    }
    hole_loops.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, hole) in hole_loops {
        bridge_hole(&flat, &mut outer_idx, &hole)?;
    }
    let merged_flat: Vec<[f64; 2]> = outer_idx.iter().map(|&i| flat[i]).collect();
    let local_tris = ear_clip(&merged_flat)?;
    let tris = local_tris
        .into_iter()
        .map(|[a, b, c]| [outer_idx[a], outer_idx[b], outer_idx[c]])
        .collect();
    Ok((verts, tris))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ear_clipping_and_hole_bridging_match_exact_area() {
        let concave = [
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 4.0, 0.0],
            [2.0, 2.0, 0.0],
            [0.0, 4.0, 0.0],
        ];
        let tris = triangulate_ring(&concave).unwrap();
        assert_eq!(tris.len(), 3);
        let outer = [
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 4.0, 0.0],
            [0.0, 4.0, 0.0],
        ];
        let hole = vec![
            [1.0, 1.0, 0.0],
            [3.0, 1.0, 0.0],
            [3.0, 3.0, 0.0],
            [1.0, 3.0, 0.0],
        ];
        let (verts, hole_tris) =
            triangulate_with_holes(&outer, &[hole], Some([0.0, 0.0, 1.0])).unwrap();
        let area: f64 = hole_tris
            .iter()
            .map(|&[a, b, c]| {
                cross3(sub3(verts[b], verts[a]), sub3(verts[c], verts[a]))[2].abs() * 0.5
            })
            .sum();
        assert!((area - 12.0).abs() < 1e-9);
    }
}
