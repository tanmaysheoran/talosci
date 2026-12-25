use super::super::{Result, Scene};
use super::archive::{id, Archive, Element};
use std::collections::{BTreeMap, BTreeSet};

const HEX_FACES: &[[usize; 4]] = &[
    [0, 3, 2, 1],
    [4, 5, 6, 7],
    [0, 1, 5, 4],
    [1, 2, 6, 5],
    [2, 3, 7, 6],
    [3, 0, 4, 7],
];
const TET_FACES: &[[usize; 4]] = &[[0, 2, 1, 4], [0, 1, 3, 4], [1, 2, 3, 4], [2, 0, 3, 4]];
const SOLID_QUADRATIC_WARNING: &str =
    "Quadratic solid faces are linearized at the corner nodes; midside curvature is omitted.";
const SURFACE_QUADRATIC_WARNING: &str =
    "Quadratic shell/plane faces are linearized at the corner nodes; midside curvature is omitted.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Topology {
    Hex,
    Tet,
    Surface,
}

pub(super) struct Shape {
    pub name: &'static str,
    pub topology: Topology,
    pub source_nodes: usize,
    pub corner_count: usize,
    pub quadratic: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Face {
    pub nodes: [u32; 4],
    pub owner: usize,
    pub surface: bool,
}

pub(super) fn shape(kind: u32) -> Result<Shape> {
    let (name, topology, source_nodes, corner_count, quadratic) = match kind {
        45 => ("SOLID45", Topology::Hex, 8, 8, false),
        65 => ("SOLID65", Topology::Hex, 8, 8, false),
        70 => ("SOLID70", Topology::Hex, 8, 8, false),
        185 => ("SOLID185", Topology::Hex, 8, 8, false),
        90 => ("SOLID90", Topology::Hex, 20, 8, true),
        95 => ("SOLID95", Topology::Hex, 20, 8, true),
        186 => ("SOLID186", Topology::Hex, 20, 8, true),
        285 => ("SOLID285", Topology::Tet, 4, 4, false),
        92 => ("SOLID92", Topology::Tet, 10, 4, true),
        187 => ("SOLID187", Topology::Tet, 10, 4, true),
        41 => ("SHELL41", Topology::Surface, 4, 4, false),
        63 => ("SHELL63", Topology::Surface, 4, 4, false),
        181 => ("SHELL181", Topology::Surface, 4, 4, false),
        42 => ("PLANE42", Topology::Surface, 4, 4, false),
        182 => ("PLANE182", Topology::Surface, 4, 4, false),
        93 => ("SHELL93", Topology::Surface, 8, 4, true),
        281 => ("SHELL281", Topology::Surface, 8, 4, true),
        82 => ("PLANE82", Topology::Surface, 8, 4, true),
        183 => ("PLANE183", Topology::Surface, 8, 4, true),
        _ => return Err(format!("unsupported CDB element kind {kind}")),
    };
    Ok(Shape {
        name,
        topology,
        source_nodes,
        corner_count,
        quadratic,
    })
}

pub(super) fn parse_et_kind(name: &str) -> Result<u32> {
    let (prefix, digits) = ["SOLID", "SHELL", "PLANE"]
        .into_iter()
        .find_map(|prefix| name.strip_prefix(prefix).map(|rest| (Some(prefix), rest)))
        .unwrap_or((None, name));
    let number = id(digits)?;
    if let (Some(prefix), Ok(spec)) = (prefix, shape(number)) {
        if !spec.name.starts_with(prefix) {
            return Err(format!("unsupported CDB element kind {name}"));
        }
    }
    Ok(number)
}

pub(super) fn element_kind(archive: &Archive, element: &Element) -> Result<u32> {
    archive.types.get(&element.type_id).copied().ok_or_else(|| {
        format!(
            "CDB element {} has no ET definition for type {}",
            element.id, element.type_id
        )
    })
}

fn connectivity_error(spec: &Shape, element: &Element) -> String {
    format!(
        "unsupported degenerate or incorrect {} connectivity for element {}",
        spec.name, element.id
    )
}

fn collapse_face(raw: [u32; 4]) -> Option<[u32; 4]> {
    let mut out = [0u32; 4];
    let mut len = 0;
    for node in raw {
        if len == 0 || out[len - 1] != node {
            out[len] = node;
            len += 1;
        }
    }
    if len > 1 && out[len - 1] == out[0] {
        len -= 1;
        out[len] = 0;
    }
    (len >= 3).then_some(out)
}

fn hex_faces(spec: &Shape, element: &Element) -> Result<Vec<[u32; 4]>> {
    if element.node_ids.len() != spec.source_nodes {
        return Err(connectivity_error(spec, element));
    }
    let corners = &element.node_ids[..spec.corner_count];
    let unique_corners: BTreeSet<u32> = corners.iter().copied().collect();
    let valid = match unique_corners.len() {
        8 => {
            element
                .node_ids
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                .len()
                == spec.source_nodes
        }
        6 => corners[2] == corners[3] && corners[6] == corners[7],
        5 => corners[4] == corners[5] && corners[5] == corners[6] && corners[6] == corners[7],
        4 => {
            corners[2] == corners[3]
                && corners[4] == corners[5]
                && corners[5] == corners[6]
                && corners[6] == corners[7]
        }
        _ => false,
    };
    if !valid {
        return Err(connectivity_error(spec, element));
    }
    Ok(HEX_FACES
        .iter()
        .filter_map(|face| collapse_face(face.map(|index| element.node_ids[index])))
        .collect())
}

fn tet_faces(spec: &Shape, element: &Element) -> Result<Vec<[u32; 4]>> {
    let unique: BTreeSet<u32> = element.node_ids.iter().copied().collect();
    if element.node_ids.len() != spec.source_nodes || unique.len() != spec.source_nodes {
        return Err(connectivity_error(spec, element));
    }
    Ok(TET_FACES
        .iter()
        .map(|face| {
            face.map(|index| {
                if index < 4 {
                    element.node_ids[index]
                } else {
                    0
                }
            })
        })
        .collect())
}

fn surface_face(spec: &Shape, element: &Element) -> Result<[u32; 4]> {
    let count = element.node_ids.len();
    let (tri_len, quad_len) = if spec.quadratic { (6, 8) } else { (3, 4) };
    if count == tri_len {
        let unique: BTreeSet<u32> = element.node_ids.iter().copied().collect();
        if unique.len() != tri_len {
            return Err(connectivity_error(spec, element));
        }
        return Ok([
            element.node_ids[0],
            element.node_ids[1],
            element.node_ids[2],
            0,
        ]);
    }
    if count != quad_len {
        return Err(connectivity_error(spec, element));
    }
    let corners = &element.node_ids[..4];
    let unique_corners: BTreeSet<u32> = corners.iter().copied().collect();
    if unique_corners.len() == 4 {
        let unique_all: BTreeSet<u32> = element.node_ids.iter().copied().collect();
        if unique_all.len() != quad_len {
            return Err(connectivity_error(spec, element));
        }
        return Ok([corners[0], corners[1], corners[2], corners[3]]);
    }
    if corners[2] == corners[3] && unique_corners.len() == 3 {
        return Ok([corners[0], corners[1], corners[2], 0]);
    }
    Err(connectivity_error(spec, element))
}

pub(super) fn faces(archive: &Archive, scene: &mut Scene) -> Result<Vec<Face>> {
    let mut incidence = BTreeMap::new();
    let mut surface_faces = Vec::new();
    for (owner, element) in archive.elements.iter().enumerate() {
        let spec = shape(element_kind(archive, element)?)?;
        match spec.topology {
            Topology::Hex | Topology::Tet => {
                let extracted = if spec.topology == Topology::Hex {
                    hex_faces(&spec, element)?
                } else {
                    tet_faces(&spec, element)?
                };
                if spec.quadratic {
                    scene.warn(SOLID_QUADRATIC_WARNING);
                }
                for nodes in extracted {
                    let mut key = nodes;
                    key.sort_unstable();
                    let entry = incidence.entry(key).or_insert((
                        Face {
                            nodes,
                            owner,
                            surface: false,
                        },
                        0usize,
                    ));
                    entry.1 += 1;
                    if entry.1 > 2 {
                        return Err("CDB solid faces have non-manifold incidence".into());
                    }
                }
            }
            Topology::Surface => {
                let nodes = surface_face(&spec, element)?;
                if spec.quadratic {
                    scene.warn(SURFACE_QUADRATIC_WARNING);
                }
                surface_faces.push(Face {
                    nodes,
                    owner,
                    surface: true,
                });
            }
        }
    }
    let mut boundary: Vec<_> = incidence
        .into_values()
        .filter_map(|(face, count)| (count == 1).then_some(face))
        .collect();
    boundary.extend(surface_faces);
    boundary.sort_unstable_by_key(|face| (face.owner, face.nodes));
    Ok(boundary)
}

fn triangle_normal(archive: &Archive, triangle: [u32; 3]) -> [f64; 3] {
    let [a, b, c] = triangle.map(|id| archive.nodes[&id]);
    let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
    let v: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

fn unique_corner_center(archive: &Archive, corners: &[u32]) -> [f64; 3] {
    let unique: BTreeSet<u32> = corners.iter().copied().collect();
    let count = unique.len() as f64;
    std::array::from_fn(|axis| {
        unique
            .iter()
            .map(|node_id| archive.nodes[node_id][axis] / count)
            .sum()
    })
}

pub(super) fn face_triangles(
    archive: &Archive,
    owner: &Element,
    face: Face,
) -> Result<([[u32; 3]; 2], usize)> {
    let [a, b, c, d] = face.nodes;
    let count = if d == 0 { 1 } else { 2 };
    let mut triangles = [[a, b, c], [a, c, d]];
    if face.surface {
        for triangle in &triangles[..count] {
            let normal = triangle_normal(archive, *triangle);
            if !normal.iter().all(|v| v.is_finite()) || normal.iter().all(|&v| v == 0.0) {
                return Err(format!(
                    "degenerate CDB exterior face on element {}",
                    owner.id
                ));
            }
        }
        return Ok((triangles, count));
    }
    let spec = shape(element_kind(archive, owner)?)?;
    let center = unique_corner_center(archive, &owner.node_ids[..spec.corner_count]);
    for triangle in &mut triangles[..count] {
        let p0 = archive.nodes[&triangle[0]];
        let normal = triangle_normal(archive, *triangle);
        let orientation: f64 = (0..3).map(|i| normal[i] * (p0[i] - center[i])).sum();
        if !orientation.is_finite() || orientation == 0.0 {
            return Err(format!(
                "degenerate CDB exterior face on element {}",
                owner.id
            ));
        }
        if orientation < 0.0 {
            triangle.swap(1, 2);
        }
    }
    Ok((triangles, count))
}
