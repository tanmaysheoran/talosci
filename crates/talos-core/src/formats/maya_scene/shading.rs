use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::mesh::span;
use super::syntax::{number, triple, Document, DEFAULT_GROUP};

type ComponentLists<'a> = (&'a [&'a str], Option<&'a [&'a str]>);

#[derive(Clone)]
pub(super) struct Material<'a> {
    pub name: &'a str,
    pub srgb: [f32; 3],
    pub source: Option<[f64; 3]>,
    shader: Option<usize>,
}

pub(super) fn materials<'a>(
    document: &Document<'a>,
    node: usize,
    face_count: usize,
    warnings: &mut BTreeSet<&'static str>,
) -> (Vec<Option<usize>>, BTreeMap<usize, Material<'a>>) {
    let mut groups = BTreeMap::new();
    let mut whole = None;
    let mut specific = BTreeMap::new();
    let mut ambiguous = false;
    let mut assignment_work = 0;
    for (source, dest) in &document.outgoing[node] {
        if document.nodes[dest.node].kind != "shadingEngine"
            || !matches!(dest.attr.split('[').next(), Some("dsm" | "dagSetMembers"))
        {
            continue;
        }
        let id = dest.node;
        if document.nodes[id].name == DEFAULT_GROUP
            && matches!(
                source.split(['.', '[']).next(),
                Some("ciog" | "compInstObjGroups")
            )
        {
            warnings.insert("Maya component-only default group links were omitted.");
            continue;
        }
        if matches!(
            *source,
            "iog" | "iog[0]" | "instObjGroups" | "instObjGroups[0]"
        ) {
            ambiguous |= whole.is_some_and(|prior| prior != id);
            whole = Some(id);
        } else {
            let Some(group) = object_group(source) else {
                warnings.insert("Unsupported Maya shading membership was omitted.");
                ambiguous = true;
                continue;
            };
            let ranges = components(document, node, group).and_then(|(included, removed)| {
                Some((
                    face_ranges(included, face_count)?,
                    removed.map_or(Some(Vec::new()), |data| face_ranges(data, face_count))?,
                ))
            });
            let Some((ranges, removed)) = ranges else {
                warnings.insert("Unresolved Maya face shading membership was omitted.");
                ambiguous = true;
                continue;
            };
            assignment_work += ranges
                .iter()
                .chain(&removed)
                .map(|(a, b)| b - a + 1)
                .sum::<usize>();
            if assignment_work > super::MAX_TRIANGLES * 4 {
                warnings.insert("Maya face shading membership exceeds the assignment budget.");
                return (vec![None; face_count], BTreeMap::new());
            }
            let removed: BTreeSet<_> = removed
                .into_iter()
                .flat_map(|(first, last)| first..=last)
                .collect();
            for face in ranges
                .into_iter()
                .flat_map(|(first, last)| first..=last)
                .filter(|face| !removed.contains(face))
            {
                ambiguous |= specific.insert(face, id).is_some_and(|prior| prior != id);
            }
        }
        if let std::collections::btree_map::Entry::Vacant(slot) = groups.entry(id) {
            slot.insert(material(document, id, warnings));
        }
    }
    if ambiguous {
        warnings.insert("Ambiguous Maya shading memberships were omitted.");
        return (vec![None; face_count], BTreeMap::new());
    }
    let used = (0..face_count)
        .map(|face| specific.get(&face).copied().or(whole))
        .collect();
    (used, groups)
}

fn object_group(plug: &str) -> Option<usize> {
    let (instances, group) = plug.split_once('.')?;
    if !matches!(
        instances,
        "iog" | "iog[0]" | "instObjGroups" | "instObjGroups[0]"
    ) {
        return None;
    }
    let group = group
        .strip_prefix("og[")
        .or_else(|| group.strip_prefix("objectGroups["))?;
    group.strip_suffix(']')?.parse().ok()
}

fn components<'a>(document: &'a Document, mesh: usize, group: usize) -> Option<ComponentLists<'a>> {
    let local_prefix = format!("iog[0].og[{group}]");
    let implicit_prefix = format!("iog.og[{group}]");
    let long_prefix = format!("instObjGroups[0].objectGroups[{group}]");
    let same_group = |plug: &str, tails: &[&str]| {
        [
            local_prefix.as_str(),
            implicit_prefix.as_str(),
            long_prefix.as_str(),
        ]
        .into_iter()
        .any(|prefix| {
            plug.strip_prefix(prefix)
                .is_some_and(|rest| tails.contains(&rest))
        })
    };
    if let Some((_, data)) = document.nodes[mesh]
        .attrs
        .iter()
        .rev()
        .find(|(key, _)| same_group(key, &[".gcl", ".objectGrpCompList"]))
    {
        return Some((data.as_slice(), None));
    }
    let (group_id, _) = document.incoming[mesh].iter().find(|(from, target)| {
        matches!(from.attr, "id" | "groupId") && same_group(target, &[".gid", ".objectGroupId"])
    })?;
    let mut link = document.input(mesh, &["i", "inMesh"])?;
    for _ in 0..128 {
        let node = document.nodes.get(link.node)?;
        if node.kind != "groupParts" || !matches!(link.attr, "og" | "outputGeometry") {
            break;
        }
        if document
            .input(link.node, &["gi", "groupId"])
            .is_some_and(|id| id.node == group_id.node && matches!(id.attr, "id" | "groupId"))
        {
            return Some((
                node.attr(&["ic", "inputComponents"])?,
                node.attr(&["irc", "inputRemoveComponent"]),
            ));
        }
        link = document.input(link.node, &["ig", "inputGeometry"])?;
    }
    None
}

fn face_ranges(data: &[&str], face_count: usize) -> Option<Vec<(usize, usize)>> {
    let [count, ranges @ ..] = data else {
        return None;
    };
    if count.parse::<usize>().ok()? != ranges.len() || ranges.len() > 4096 {
        return None;
    }
    ranges
        .iter()
        .map(|range| {
            let (first, last) = span(range.strip_prefix("f[")?).ok()?;
            (last < face_count).then_some((first, last))
        })
        .collect()
}

fn material<'a>(
    document: &Document<'a>,
    group: usize,
    warnings: &mut BTreeSet<&'static str>,
) -> Material<'a> {
    let group_name = document.nodes[group].name;
    let fallback = Material {
        name: group_name,
        srgb: [0.65; 3],
        source: None,
        shader: None,
    };
    let Some(source) = document.input(group, &["ss", "surfaceShader"]) else {
        warnings.insert(if group_name == DEFAULT_GROUP {
            "Maya default shading group has no saved surface shader; displayed with neutral color."
        } else {
            "Some Maya shading groups have no supported surface shader."
        });
        return fallback;
    };
    let Some(node) = document.nodes.get(source.node) else {
        warnings.insert("Maya surface shader is not defined in the scene.");
        return fallback;
    };
    if !matches!(source.attr, "oc" | "outColor") {
        warnings.insert("Unsupported Maya surface shader output was displayed with neutral color.");
        return fallback;
    }
    let fallback = Material {
        name: node.name,
        shader: Some(source.node),
        ..fallback
    };
    let aliases: &[&str] = match node.kind {
        "standardSurface" => &["bc", "baseColor"],
        "lambert" | "blinn" | "phong" => &["c", "color"],
        "surfaceShader" => &["oc", "outColor"],
        _ => {
            warnings.insert("Unsupported Maya shader was displayed with neutral color.");
            return fallback;
        }
    };
    if document.incoming[source.node].iter().any(|(_, attr)| {
        aliases.iter().any(|alias| {
            attr.starts_with(alias)
                && (attr.len() == alias.len()
                    || (attr.len() == alias.len() + 1
                        && attr
                            .as_bytes()
                            .last()
                            .is_some_and(|b| b"rgbRGB".contains(b))))
        })
    }) {
        warnings.insert("Connected Maya shader inputs are not evaluated; displayed colors use stored constants.");
    }
    let Some(rgb) = node.attr(aliases).and_then(|words| triple(words).ok()) else {
        warnings.insert("No stored Maya shader color; displayed with neutral color.");
        return fallback;
    };
    let linear = match document.color_space {
        Some("ACEScg") => [
            1.705_05 * rgb[0] - 0.621_79 * rgb[1] - 0.083_26 * rgb[2],
            -0.130_26 * rgb[0] + 1.140_80 * rgb[1] - 0.010_55 * rgb[2],
            -0.024_00 * rgb[0] - 0.128_97 * rgb[1] + 1.152_97 * rgb[2],
        ],
        None | Some("scene-linear Rec.709-sRGB" | "linear sRGB" | "sRGB") => rgb,
        Some(_) => {
            warnings.insert("Maya color space is unsupported; displayed with neutral color.");
            return Material {
                source: Some(rgb),
                ..fallback
            };
        }
    };
    if linear.iter().any(|v| !v.is_finite()) {
        warnings.insert("Maya shader colors exceed the preview's finite color range.");
        return Material {
            source: Some(rgb),
            ..fallback
        };
    }
    let srgb = if document.color_space == Some("sRGB") {
        rgb.map(|v| v.clamp(0., 1.) as f32)
    } else {
        linear.map(to_srgb)
    };
    Material {
        srgb,
        source: Some(rgb),
        ..fallback
    }
}

fn to_srgb(linear: f64) -> f32 {
    let linear = linear.clamp(0., 1.);
    if linear <= 0.003_130_8 {
        (linear * 12.92) as f32
    } else {
        (1.055 * linear.powf(1. / 2.4) - 0.055) as f32
    }
}

pub(super) fn source_properties(document: &Document, material: &Material, properties: &mut Value) {
    if let Some([r, g, b]) = material.source {
        properties["source_color_r"] = json!(r);
        properties["source_color_g"] = json!(g);
        properties["source_color_b"] = json!(b);
    }
    let Some(shader) = material.shader.map(|index| &document.nodes[index]) else {
        return;
    };
    properties["shader_type"] = json!(shader.kind);
    if let Some(uid) = shader.uid {
        properties["shader_uuid"] = json!(uid);
    }
    if shader.kind == "standardSurface" {
        for (key, aliases) in [
            ("base_weight", ["b", "base"]),
            ("metalness", ["mt", "metalness"]),
            ("specular_roughness", ["sr", "specularRoughness"]),
        ] {
            if let Some([raw]) = shader.attr(&aliases) {
                if let Ok(value) = number(raw) {
                    properties[key] = json!(value);
                }
            }
        }
    }
}
