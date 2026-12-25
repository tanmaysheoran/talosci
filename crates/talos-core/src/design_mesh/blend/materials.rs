use super::super::geom::linear_to_srgb;
use super::super::{Result, Scene};
use super::archive::{Archive, Record};
use std::collections::HashSet;

const MAX_NODES: usize = 512;
const MAX_SOCKETS: usize = 64;
const SH_NODE_BSDF_DIFFUSE: i32 = 115;
const SH_NODE_BSDF_PRINCIPLED: i32 = 193;
const FALLBACK_COLOR: [f32; 3] = [0.7; 3];

pub(super) struct Material {
    pub name: String,
    pub raw: [f32; 3],
    pub color: [f32; 3],
    pub alpha: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ShaderKind {
    Emission = 0,
    Diffuse = 1,
    Principled = 2,
}

fn shader_kind(node: Record<'_, '_>) -> Result<Option<ShaderKind>> {
    if node.has("idname") {
        let idname = node.cstr("idname")?;
        let matched = match idname.as_str() {
            "ShaderNodeBsdfPrincipled" => Some(ShaderKind::Principled),
            "ShaderNodeBsdfDiffuse" => Some(ShaderKind::Diffuse),
            "ShaderNodeEmission" => Some(ShaderKind::Emission),
            _ => None,
        };
        if matched.is_some() || !idname.is_empty() {
            return Ok(matched);
        }
    }
    if node.has("type") {
        return Ok(match node.i32("type")? {
            SH_NODE_BSDF_PRINCIPLED => Some(ShaderKind::Principled),
            SH_NODE_BSDF_DIFFUSE => Some(ShaderKind::Diffuse),
            _ => None,
        });
    }
    Ok(None)
}

fn socket_color(
    archive: &Archive<'_>,
    node: Record<'_, '_>,
    scene: &mut Scene,
) -> Result<Option<[f32; 4]>> {
    if !node.has("inputs") {
        return Ok(None);
    }
    let mut ptr = node.substruct("inputs")?.pointer(&["first"])?;
    let mut visited = HashSet::new();
    for _ in 0..MAX_SOCKETS {
        if ptr == 0 || !visited.insert(ptr) || archive.is_linked(ptr) {
            break;
        }
        let socket = archive.record_at(ptr, "bNodeSocket")?;
        let name = if socket.has("name") {
            socket.cstr("name")?
        } else {
            String::new()
        };
        let identifier = if socket.has("identifier") {
            socket.cstr("identifier")?
        } else {
            String::new()
        };
        if matches!(name.as_str(), "Base Color" | "Color")
            || matches!(identifier.as_str(), "Base Color" | "Color")
        {
            if socket.has("link") && socket.pointer(&["link"])? != 0 {
                scene.warn(
                    "Material node links are not evaluated; socket default colors are shown.",
                );
            }
            if socket.has("default_value") {
                let value_ptr = socket.pointer(&["default_value"])?;
                if value_ptr != 0 {
                    if let Ok(rgba) = archive.record_at(value_ptr, "bNodeSocketValueRGBA") {
                        return Ok(Some(rgba.float_array::<4>("value")?));
                    }
                }
            }
        }
        ptr = if socket.has("next") {
            socket.pointer(&["next"])?
        } else {
            0
        };
    }
    Ok(None)
}

fn node_base_color(
    archive: &Archive<'_>,
    nodetree_ptr: u64,
    scene: &mut Scene,
) -> Result<Option<[f32; 4]>> {
    if nodetree_ptr == 0 {
        return Ok(None);
    }
    if archive.is_linked(nodetree_ptr) {
        scene.warn("Linked-library material node trees are unavailable; stored colors are shown.");
        return Ok(None);
    }
    let tree = archive.record_at(nodetree_ptr, "bNodeTree")?;
    if !tree.has("nodes") {
        return Ok(None);
    }
    let mut ptr = tree.substruct("nodes")?.pointer(&["first"])?;
    let mut visited = HashSet::new();
    let mut best: Option<(ShaderKind, [f32; 4])> = None;
    for _ in 0..MAX_NODES {
        if ptr == 0 || !visited.insert(ptr) || archive.is_linked(ptr) {
            break;
        }
        let node = archive.record_at(ptr, "bNode")?;
        if let Some(kind) = shader_kind(node)? {
            if best.is_none_or(|(current, _)| kind > current) {
                if let Some(rgba) = socket_color(archive, node, scene)? {
                    best = Some((kind, rgba));
                    if kind == ShaderKind::Principled {
                        break;
                    }
                }
            }
        }
        ptr = if node.has("next") {
            node.pointer(&["next"])?
        } else {
            0
        };
    }
    Ok(best.map(|(_, rgba)| rgba))
}

pub(super) fn read(
    archive: &Archive<'_>,
    address: u64,
    scene: &mut Scene,
) -> Result<Option<Material>> {
    if address == 0 {
        return Ok(None);
    }
    if archive.is_linked(address) {
        scene.warn("Linked-library materials are unavailable; linked files are not opened.");
        return Ok(None);
    }
    let record = archive.record(archive.resolve(address, b"MA\0\0")?, "Material")?;
    if record.pointer(&["id", "lib"])? != 0 {
        scene.warn("Linked-library materials are unavailable; linked files are not opened.");
        return Ok(None);
    }
    let has_use_nodes = record.has("use_nodes");
    let use_nodes = if has_use_nodes {
        record.uint("use_nodes")? != 0
    } else {
        archive.version >= 280
    };
    let nodetree_ptr = if record.has("nodetree") {
        record.pointer(&["nodetree"])?
    } else {
        0
    };
    if archive.version < 280 && record.has("mtex") && record.nonzero_pointers("mtex")? {
        scene.warn("Texture slots are not sampled; stored diffuse colors are shown.");
    }
    let fallback_raw = if record.has("r") && record.has("g") && record.has("b") {
        [record.f32("r")?, record.f32("g")?, record.f32("b")?]
    } else {
        FALLBACK_COLOR
    };
    let alpha = if record.has("alpha") {
        record.f32("alpha")?
    } else if record.has("a") {
        record.f32("a")?
    } else {
        1.0
    };
    let (raw, color, from_nodes) =
        if (archive.version >= 280 && use_nodes) || (use_nodes && nodetree_ptr != 0) {
            match node_base_color(archive, nodetree_ptr, scene) {
                Ok(Some([r, g, b, _])) => (
                    [r, g, b],
                    [linear_to_srgb(r), linear_to_srgb(g), linear_to_srgb(b)],
                    true,
                ),
                _ => (
                    fallback_raw,
                    fallback_raw.map(|channel| channel.clamp(0.0, 1.0)),
                    false,
                ),
            }
        } else {
            (
                fallback_raw,
                fallback_raw.map(|channel| channel.clamp(0.0, 1.0)),
                false,
            )
        };
    if archive.version < 280 && use_nodes && !from_nodes {
        scene.warn("Material node graphs are not evaluated; stored diffuse colors are shown.");
    }
    if alpha != 1.0 {
        scene.warn(
            "Material transparency is recorded as a property; the preview surface is opaque.",
        );
    }
    Ok(Some(Material {
        name: record.id(b"MA")?,
        raw,
        color,
        alpha,
    }))
}
