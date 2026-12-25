mod lexer;
mod mesh;
mod shading;
mod syntax;
mod transform;
mod triangulate;
mod visibility;

#[cfg(test)]
mod plane_tests;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap};
use std::io::{self, Write};

use serde::Serialize;
use serde_json::{json, Value};

use super::native::maya_ascii::length_unit;
use syntax::Document;

const MAX_TRIANGLES: usize = 200_000;
const MAX_VERTICES: usize = 600_000;
const MAX_OBJECTS: usize = 10_000;
const MAX_WORK: usize = 30_000_000;
const MAX_INPUT: usize = 32 * 1024 * 1024;
const MAX_JSON: usize = 16 * 1024 * 1024;
const NEUTRAL: [f32; 3] = [0.65; 3];

/// Decode supported static Maya ASCII meshes from inert source bytes.
pub fn scene(bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() > MAX_INPUT {
        return Err("Maya source exceeds scene byte budget".into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "Maya scene text is not UTF-8")?;
    let header = text.lines().next().and_then(|line| {
        line.strip_prefix("//Maya ASCII ")?
            .trim_end()
            .strip_suffix(" scene")
    });
    if !header.is_some_and(|version| {
        version.len() <= 64
            && version.bytes().next().is_some_and(|b| b.is_ascii_digit())
            && version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    }) {
        return Err("Maya ASCII scene header is missing or malformed".into());
    }
    let document = Document::read(text)?;
    let mut warnings = BTreeSet::new();
    if document.inert {
        warnings.insert(
            "Maya scripts and external references are inert and were not evaluated.".into(),
        );
    }
    if document.textures {
        warnings.insert("Maya texture networks are not evaluated by the static reader.".into());
    }
    if document.nodes.iter().any(|node| {
        matches!(
            node.kind,
            "nurbsSurface"
                | "nurbsCurve"
                | "subdiv"
                | "gpuCache"
                | "mayaUsdProxyShape"
                | "assemblyReference"
                | "particle"
                | "nParticle"
        )
    }) {
        warnings.insert("Maya non-mesh or externally evaluated shapes were omitted.".into());
    }
    if document.color_space == Some("ACEScg") {
        warnings.insert("Stored ACEScg material colors use a clipped sRGB preview; Maya view transforms are not evaluated.".into());
    } else if document.color_space.is_none() {
        warnings.insert(
            "Maya color space is unspecified; stored shader colors are treated as linear sRGB."
                .into(),
        );
    }
    let mut geometry = Geometry::default();
    let mut objects = Vec::new();
    let mut work = 0;
    let mut first_omission = None;
    let visibility = visibility::inherited(&document);
    for (id, node) in document.nodes.iter().enumerate() {
        if node.kind != "mesh"
            || matches!(
                node.attr(&["io", "intermediateObject"]),
                Some(["yes" | "on" | "1" | "true"])
            )
        {
            continue;
        }
        if visibility[id].unresolved {
            warnings.insert(visibility::UNRESOLVED.into());
        }
        if !visibility[id].shown {
            continue;
        }
        match decode_shape(&document, id, &mut work) {
            Ok(shape) => add_shape(
                &document,
                id,
                shape,
                &mut geometry,
                &mut objects,
                &mut warnings,
            )?,
            Err(reason) => {
                if first_omission.is_none() {
                    first_omission = Some(reason.clone());
                }
                warnings.insert(reason);
            }
        }
    }
    if objects.is_empty() {
        return Err(first_omission.unwrap_or_else(|| "No supported visible Maya mesh".into()));
    }
    let payload = Payload {
        provenance: "Maya ASCII static geometry and stored shader properties",
        units: document.units.as_deref().unwrap_or("cm"),
        up_axis: "y",
        objects,
        warnings,
        geometry,
    };
    let value = serde_json::to_value(payload).map_err(|error| error.to_string())?;
    serde_json::to_writer(JsonBudget(MAX_JSON), &value)
        .map_err(|_| "Maya scene exceeds the serialized JSON budget")?;
    Ok(value)
}

#[derive(Default, Serialize)]
struct Geometry {
    positions: Vec<f32>,
    indices: Vec<u32>,
    vertex_colors: Vec<f32>,
}

#[derive(Serialize)]
struct Object<'a> {
    id: String,
    name: &'a str,
    first_triangle: usize,
    triangle_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    material: Option<&'a str>,
    properties: Value,
}

#[derive(Serialize)]
struct Payload<'a> {
    provenance: &'static str,
    units: &'a str,
    up_axis: &'static str,
    objects: Vec<Object<'a>>,
    warnings: BTreeSet<String>,
    geometry: Geometry,
}

struct JsonBudget(usize);

impl Write for JsonBudget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or_else(|| io::Error::other("scene JSON byte budget exceeded"))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Shape {
    points: Vec<[f32; 3]>,
    faces: Vec<Vec<[usize; 3]>>,
    generator: Option<usize>,
}

fn decode_shape(document: &Document, id: usize, total_work: &mut usize) -> Result<Shape, String> {
    let world = transform::world(document, id)?;
    let topology = mesh::read(document, id, total_work)?;
    let points: Vec<_> = topology
        .points
        .iter()
        .map(|&point| world.point(point).map(|component| component as f32))
        .collect();
    if points.iter().flatten().any(|v| !v.is_finite()) {
        return Err("Maya world positions exceed the preview's finite coordinate range".into());
    }
    let preview_points: Vec<_> = points.iter().map(|p| p.map(f64::from)).collect();
    let mut face_triangles = Vec::new();
    let mut triangles = 0;
    for face in topology.faces {
        triangles += face.len() - 2;
        if triangles > MAX_TRIANGLES {
            return Err("Maya shape exceeds the scene triangle budget".into());
        }
        face_triangles.push(triangulate::polygon(&preview_points, &face)?);
    }
    Ok(Shape {
        points,
        faces: face_triangles,
        generator: topology.generator,
    })
}

fn add_shape<'a>(
    document: &Document<'a>,
    node: usize,
    shape: Shape,
    geometry: &mut Geometry,
    objects: &mut Vec<Object<'a>>,
    warnings: &mut BTreeSet<String>,
) -> Result<(), String> {
    let mut shading_warnings = BTreeSet::new();
    let (assignments, materials) =
        shading::materials(document, node, shape.faces.len(), &mut shading_warnings);
    warnings.extend(shading_warnings.into_iter().map(str::to_owned));
    let source = &document.nodes[node];
    let mut vertices = HashMap::new();
    let mixed = assignments.windows(2).any(|pair| pair[0] != pair[1]);
    let mut first_face = 0;
    for group in assignments.chunk_by(|a, b| a == b) {
        let material_id = group[0];
        let material = material_id.and_then(|id| materials.get(&id));
        let color = material.map_or(NEUTRAL, |mat| mat.srgb);
        let first_triangle = geometry.indices.len() / 3;
        let end_face = first_face + group.len();
        for index in shape.faces[first_face..end_face].iter().flatten().flatten() {
            if geometry.indices.len() == MAX_TRIANGLES * 3 {
                return Err("Maya scene triangle budget exceeded".into());
            }
            let vertex = match vertices.entry((*index, material_id)) {
                std::collections::hash_map::Entry::Occupied(slot) => *slot.get(),
                std::collections::hash_map::Entry::Vacant(slot) => {
                    let index_out = geometry.positions.len() / 3;
                    if index_out == MAX_VERTICES {
                        return Err("Maya scene vertex budget exceeded".into());
                    }
                    geometry.positions.extend(shape.points[*index]);
                    geometry.vertex_colors.extend(color);
                    *slot.insert(index_out as u32)
                }
            };
            geometry.indices.push(vertex);
        }
        if objects.len() == MAX_OBJECTS {
            return Err("Maya scene object budget exceeded".into());
        }
        let mut properties = json!({
            "dag_path": source.path,
            "node_type": source.kind,
            "first_source_face": first_face,
            "source_face_count": group.len(),
        });
        if let Some(uid) = source.uid {
            properties["maya_uuid"] = json!(uid);
        }
        if let Some(generator) = shape.generator {
            properties["generator"] = json!(document.nodes[generator].name);
        }
        if let Some(id) = material_id {
            properties["shading_group"] = json!(document.nodes[id].name);
        }
        if let Some(material) = material {
            shading::source_properties(document, material, &mut properties);
            if let Some(space) = document.color_space {
                properties["source_color_space"] = json!(space);
            }
        }
        objects.push(Object {
            id: if mixed {
                format!("{}#f{first_face}", source.path)
            } else {
                source.path.clone()
            },
            name: source.name,
            first_triangle,
            triangle_count: geometry.indices.len() / 3 - first_triangle,
            material: material.map(|mat| mat.name),
            properties,
        });
        first_face = end_face;
    }
    Ok(())
}
