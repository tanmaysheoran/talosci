use super::syntax::{number, triple, Document, Node};

#[derive(Clone, Copy)]
pub(super) struct Affine {
    origin: [f64; 3],
    axes: [[f64; 3]; 3],
}

impl Affine {
    const IDENTITY: Self = Self {
        origin: [0.; 3],
        axes: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
    };

    fn vector(self, point: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| (0..3).map(|axis| self.axes[axis][i] * point[axis]).sum())
    }

    pub fn point(self, point: [f64; 3]) -> [f64; 3] {
        add(self.origin, self.vector(point))
    }

    fn compose(self, inner: Self) -> Self {
        Self {
            origin: self.point(inner.origin),
            axes: inner.axes.map(|axis| self.vector(axis)),
        }
    }
}

pub(super) fn world(document: &Document, node: usize) -> Result<Affine, String> {
    let mesh = &document.nodes[node];
    let mut world = Affine::IDENTITY;
    let mut depth = 0;
    let mut parent = mesh.parent;
    while let Some(index) = parent {
        if depth == 64 {
            return Err("Maya DAG depth exceeds scene budget".into());
        }
        depth += 1;
        let node = &document.nodes[index];
        if node.kind != "transform" {
            return Err("Maya mesh has an unsupported parent transform type".into());
        }
        if document.incoming[index]
            .iter()
            .any(|(_, attr)| !matches!(*attr, "msg" | "message" | "iog" | "drawOverride" | "do"))
        {
            return Err("Maya animated or connected transforms were omitted".into());
        }
        let read = |short, long, default| components(node, short, long, default);
        let t = read("t", "translate", [0.; 3])?;
        let r = read("r", "rotate", [0.; 3])?;
        let s = read("s", "scale", [1.; 3])?;
        let sh = read("sh", "shear", [0.; 3])?;
        let sp = read("sp", "scalePivot", [0.; 3])?;
        let st = read("spt", "scalePivotTranslate", [0.; 3])?;
        let rp = read("rp", "rotatePivot", [0.; 3])?;
        let rt = read("rpt", "rotatePivotTranslate", [0.; 3])?;
        let ra = read("ra", "rotateAxis", [0.; 3])?;
        let order = match node.attr(&["ro", "rotateOrder"]) {
            None | Some(["0"]) => [0, 1, 2],
            Some(["1"]) => [1, 2, 0],
            Some(["2"]) => [2, 0, 1],
            Some(["3"]) => [0, 2, 1],
            Some(["4"]) => [1, 0, 2],
            Some(["5"]) => [2, 1, 0],
            _ => return Err("invalid Maya rotation order".into()),
        };
        if node.attr(&["opm", "offsetParentMatrix"]).is_some() {
            return Err("Maya offset parent matrices are unsupported".into());
        }
        let angle = |a: [f64; 3]| a.map(|v| if document.radians { v } else { v.to_radians() });
        let (ra, r) = (angle(ra), angle(r));
        let rotation = |p| rotate(rotate(p, ra, [0, 1, 2]), r, order);
        let scaled = |p: [f64; 3]| {
            let [x, y, z] = std::array::from_fn(|i| p[i] * s[i]);
            [x + y * sh[0] + z * sh[1], y + z * sh[2], z]
        };
        let scale_origin = add(scaled(sp.map(|v| -v)), add(sp, st));
        let origin = add(rotation(sub(scale_origin, rp)), add(rp, add(rt, t)));
        let axes = Affine::IDENTITY.axes.map(|axis| rotation(scaled(axis)));
        world = Affine { origin, axes }.compose(world);
        if matches!(
            node.attr(&["it", "inheritsTransform"]),
            Some(["0" | "no" | "off"])
        ) {
            break;
        }
        parent = node.parent;
    }
    Ok(world)
}

fn components(
    node: &Node,
    short: &str,
    long: &str,
    mut result: [f64; 3],
) -> Result<[f64; 3], String> {
    let (short_parts, long_parts) = if short == "sh" {
        (["xy", "xz", "yz"], ["XY", "XZ", "YZ"])
    } else {
        (["x", "y", "z"], ["X", "Y", "Z"])
    };
    for (key, values) in &node.attrs {
        if *key == short || *key == long {
            result = triple(values)?;
            continue;
        }
        let axis = (0..3).find(|&i| {
            key.strip_prefix(short) == Some(short_parts[i])
                || key.strip_prefix(long) == Some(long_parts[i])
        });
        if let Some(axis) = axis {
            let [value] = values.as_slice() else {
                return Err("invalid Maya transform component".into());
            };
            result[axis] = number(value)?;
        }
    }
    Ok(result)
}

fn rotate(mut p: [f64; 3], angles: [f64; 3], order: [usize; 3]) -> [f64; 3] {
    for axis in order {
        let (sin, cos) = angles[axis].sin_cos();
        let i = (axis + 1) % 3;
        let j = (axis + 2) % 3;
        (p[i], p[j]) = (p[i] * cos - p[j] * sin, p[i] * sin + p[j] * cos);
    }
    p
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
