mod archive;
mod custom_data;
mod dna;
mod failure;
mod materials;
mod objects;
mod polygons;
mod record;
mod transform;
mod triangulate;
mod visibility;

use self::archive::Archive;
use self::objects::Objects;
use super::{Result, Scene};
use flate2::read::MultiGzDecoder;
use serde_json::Value;
use std::borrow::Cow;
use std::io::Read;

const MAX_BLEND_INPUT: usize = 64 * 1024 * 1024;
const ZSTD_WINDOW_LOG: u32 = 27;

fn unpack(bytes: &[u8]) -> Result<Cow<'_, [u8]>> {
    if bytes.len() > MAX_BLEND_INPUT {
        return Err("Blender input exceeds the scene limit".into());
    }
    if bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        let mut decoder = zstd::stream::read::Decoder::with_buffer(bytes)
            .map_err(|error| format!("invalid Blender zstd stream: {error}"))?;
        decoder
            .window_log_max(ZSTD_WINDOW_LOG)
            .map_err(|error| format!("invalid Blender zstd stream: {error}"))?;
        let mut out = Vec::new();
        decoder
            .take(MAX_BLEND_INPUT as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|error| format!("invalid Blender zstd stream: {error}"))?;
        if out.len() > MAX_BLEND_INPUT {
            return Err("expanded Blender input exceeds the scene limit".into());
        }
        return Ok(Cow::Owned(out));
    }
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Ok(Cow::Borrowed(bytes));
    }
    let mut out = Vec::new();
    MultiGzDecoder::new(bytes)
        .take(MAX_BLEND_INPUT as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|error| format!("invalid Blender gzip stream: {error}"))?;
    if out.len() > MAX_BLEND_INPUT {
        return Err("expanded Blender input exceeds the scene limit".into());
    }
    Ok(Cow::Owned(out))
}

/// Read local, saved surface meshes from a Blender project (2.48–5.x) without evaluating its scene.
pub fn scene(bytes: &[u8]) -> std::result::Result<Value, String> {
    let input = unpack(bytes)?;
    let archive = Archive::parse(&input)?;
    let mut scene = Scene::new(
        "Blender SDNA: local base meshes and saved world transforms",
        Some("Blender unit"),
    )
    .with_up_axis("z");
    scene.warn("Stored mesh objects are included across the file, even when Blender hides them; modifiers, animation and scripts are not evaluated.");
    if archive.version < 280 {
        scene.warn("Diffuse colors are displayed as legacy RGB swatches; render color management is not applied.");
    } else {
        scene.warn("Principled BSDF base colors are converted to sRGB; procedural shaders and render color management are not applied.");
    }
    for structure in ["ID", "Object", "Mesh"] {
        archive.dna.structure(structure)?;
    }
    let mut objects = Objects::new(&archive);
    for block in &archive.blocks {
        if objects.full() {
            scene.warn("Scene object limit reached; remaining mesh slots are omitted.");
            break;
        }
        match &block.code {
            b"LI\0\0" | b"ID\0\0" => scene.warn("Linked Blender files are not opened."),
            b"IM\0\0" => {
                scene.warn("Image textures are not sampled and external images are not opened.")
            }
            b"OB\0\0" => objects.add(*block, &mut scene)?,
            _ => {}
        }
    }
    objects.finish(&mut scene)?;
    scene.finish()
}
