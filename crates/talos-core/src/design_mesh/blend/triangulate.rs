use super::super::Result;

fn cross(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn segments_intersect(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let overlap =
        (0..2).all(|i| a[i].min(b[i]) <= c[i].max(d[i]) && c[i].min(d[i]) <= a[i].max(b[i]));
    overlap && cross(a, b, c) * cross(a, b, d) <= 0.0 && cross(c, d, a) * cross(c, d, b) <= 0.0
}

pub(super) fn triangulate(
    corners: &[u32],
    points: &[[f64; 3]],
    out: &mut Vec<[u32; 3]>,
) -> Result<()> {
    let mut normal = [0.0f64; 3];
    for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
        for (i, component) in normal.iter_mut().enumerate() {
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            *component += (a[j] - b[j]) * (a[k] + b[k]);
        }
    }
    let axis = (0..3)
        .max_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))
        .expect("three axes");
    if !normal[axis].is_finite() || normal[axis] == 0.0 {
        return Err("degenerate Blender polygon".into());
    }
    let direction = normal[axis].signum();
    if corners.len() == 3 {
        out.push([corners[0], corners[1], corners[2]]);
        return Ok(());
    }
    let flat: Vec<_> = points
        .iter()
        .map(|p| [p[(axis + 1) % 3], p[(axis + 2) % 3]])
        .collect();
    for (i, &a) in flat.iter().enumerate() {
        let b = flat[(i + 1) % flat.len()];
        if a == b
            || (i + 2..flat.len()).any(|j| {
                (i != 0 || j + 1 != flat.len())
                    && segments_intersect(a, b, flat[j], flat[(j + 1) % flat.len()])
            })
        {
            return Err("Blender polygon has intersecting or collapsed projected edges".into());
        }
    }
    let mut active: Vec<_> = (0..corners.len()).collect();
    while active.len() > 3 {
        let n = active.len();
        let ear = (0..n)
            .find_map(|i| {
                let (a, b, c) = (active[(i + n - 1) % n], active[i], active[(i + 1) % n]);
                if cross(flat[a], flat[b], flat[c]) * direction <= 0.0 {
                    return None;
                }
                let blocked = active.iter().any(|&j| {
                    j != a
                        && j != b
                        && j != c
                        && cross(flat[a], flat[b], flat[j]) * direction >= 0.0
                        && cross(flat[b], flat[c], flat[j]) * direction >= 0.0
                        && cross(flat[c], flat[a], flat[j]) * direction >= 0.0
                });
                (!blocked).then_some((i, [corners[a], corners[b], corners[c]]))
            })
            .ok_or("unsupported Blender polygon: cannot triangulate its projected corners")?;
        out.push(ear.1);
        active.remove(ear.0);
    }
    if cross(flat[active[0]], flat[active[1]], flat[active[2]]) * direction <= 0.0 {
        return Err("degenerate Blender polygon after triangulation".into());
    }
    out.push([corners[active[0]], corners[active[1]], corners[active[2]]]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projected_triangulation_preserves_concave_area_and_winding() {
        let points = [
            [0., 0., 0.],
            [3., 0., 0.],
            [3., 3., 0.],
            [2., 1., 0.],
            [0., 3., 0.],
        ];
        for (corners, direction) in [([0, 1, 2, 3, 4], 1.), ([4, 3, 2, 1, 0], -1.)] {
            let mut triangles = Vec::new();
            let polygon = corners.map(|i| points[i as usize]);
            triangulate(&corners, &polygon, &mut triangles).unwrap();
            assert_eq!(triangles.len(), 3);
            let mut area_twice = 0.;
            for triangle in triangles {
                let [a, b, c] = triangle.map(|i| points[i as usize]);
                let area = cross([a[0], a[1]], [b[0], b[1]], [c[0], c[1]]);
                assert!(area * direction > 0.);
                area_twice += area;
            }
            assert_eq!(area_twice, 12. * direction);
        }
    }

    #[test]
    fn projected_triangulation_rejects_a_crossed_ring() {
        let points = [[0., 0., 0.], [3., 3., 0.], [0., 2., 0.], [4., 0., 0.]];
        assert!(triangulate(&[0, 1, 2, 3], &points, &mut Vec::new()).is_err());
    }
}
