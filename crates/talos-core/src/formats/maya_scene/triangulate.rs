pub(super) fn polygon(points: &[[f64; 3]], ring: &[usize]) -> Result<Vec<[usize; 3]>, String> {
    let first = points[ring[0]];
    let relative: Vec<_> = ring
        .iter()
        .map(|&index| {
            let point = points[index];
            std::array::from_fn::<_, 3, _>(|axis| point[axis] - first[axis])
        })
        .collect();
    let mut normal = [0.; 3];
    for i in 0..relative.len() {
        let [x, y, z] = relative[i];
        let [u, v, w] = relative[(i + 1) % relative.len()];
        normal[0] += y * w - z * v;
        normal[1] += z * u - x * w;
        normal[2] += x * v - y * u;
    }
    let main = (0..3)
        .max_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))
        .unwrap();
    if normal[main] == 0. {
        return Err("Maya polygon has no valid surface area".into());
    }
    let points: Vec<_> = relative
        .iter()
        .map(|p| [p[(main + 1) % 3], p[(main + 2) % 3]])
        .collect();
    let direction = normal[main].signum();
    let oriented = |a, b, c| cross(points[a], points[b], points[c]) * direction;
    for a in 0..ring.len() {
        let b = (a + 1) % ring.len();
        if points[a] == points[b] {
            return Err("Maya polygon has a zero-length side".into());
        }
        for c in a + 2..ring.len() {
            let d = (c + 1) % ring.len();
            if a != d && crosses(points[a], points[b], points[c], points[d]) {
                return Err("Maya polygon is self-intersecting".into());
            }
        }
    }
    let mut active: Vec<_> = (0..ring.len()).collect();
    let mut triangles = Vec::new();
    while active.len() > 3 {
        let ear = (0..active.len())
            .find_map(|i| {
                let a = active[(i + active.len() - 1) % active.len()];
                let b = active[i];
                let c = active[(i + 1) % active.len()];
                if oriented(a, b, c) <= 0.
                    || active.iter().any(|&j| {
                        j != a
                            && j != b
                            && j != c
                            && oriented(a, b, j) >= 0.
                            && oriented(b, c, j) >= 0.
                            && oriented(c, a, j) >= 0.
                    })
                {
                    None
                } else {
                    Some((i, [ring[a], ring[b], ring[c]]))
                }
            })
            .ok_or("Maya polygon could not be triangulated")?;
        active.remove(ear.0);
        triangles.push(ear.1);
    }
    if oriented(active[0], active[1], active[2]) <= 0. {
        return Err("Maya polygon has a degenerate final triangle".into());
    }
    triangles.push([ring[active[0]], ring[active[1]], ring[active[2]]]);
    Ok(triangles)
}

fn cross(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn crosses(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    if (0..2).any(|i| a[i].max(b[i]) < c[i].min(d[i]) || c[i].max(d[i]) < a[i].min(b[i])) {
        return false;
    }
    let on_different_sides = |x: f64, y: f64| x == 0. || y == 0. || x.signum() != y.signum();
    on_different_sides(cross(a, b, c), cross(a, b, d))
        && on_different_sides(cross(c, d, a), cross(c, d, b))
}
