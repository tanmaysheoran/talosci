use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::ops::Range;

use crate::formats::container::zip::Member;
use crate::formats::input::Budget;

use super::super::{Scene, MAX_JSON};
use super::archive::{classify_blob, fusion_limits, stop_message, walk_designs, BlobKind};
use super::{make_id, ogs_package, ogs_protein, ogs_world, truncate_chars, unique_id};
use serde_json::{Map, Value};

const WORLD: &str = "ogs.blobfolder/ogs/defaultscene/world";
const STREAM: &str = "ogs.blobfolder/ogs/defaultscene/stream_mesh_000";
const PACKED_STREAM: &str = "ogs.blobfolder/ogs/defaultscene/fusion_mesh_000";
const ARCHIVE_WARNING: &str =
    "Packaged designs are shown in their saved coordinates; placements between designs are not resolved.";
const CACHE_WARNING: &str =
    "Showing saved Fusion display tessellation; parametric history, sketches, textures and material effects are not evaluated.";

#[derive(Default)]
struct Graphics<'a> {
    world: Option<&'a Member>,
    mesh: Option<&'a Member>,
    packed: Option<&'a Member>,
}

pub(super) fn scene(bytes: &[u8]) -> Option<Result<Value, String>> {
    let limits = fusion_limits();
    let mut budget = Budget::new(&limits);
    let mut scene =
        Scene::new("Autodesk Fusion OGS display tessellation", Some("cm")).with_up_axis("z");
    scene.warn(CACHE_WARNING);
    let mut ids = BTreeSet::new();
    let mut colors = Vec::new();
    let mut saw_graphics = false;
    let mut complete = true;
    let mut assembly = None;
    let mut packed_designs = BTreeSet::new();
    let mut design_count = 0;
    let result = walk_designs(bytes, &mut budget, |archive, design, budget| {
        design_count += 1;
        let mut assets = BTreeMap::<String, Graphics<'_>>::new();
        let mut brep_assets = BTreeSet::new();
        for member in archive.files() {
            let lower = member.name.to_ascii_lowercase();
            if let Some(asset) = asset_prefix(&lower, WORLD) {
                assets.entry(asset.to_owned()).or_default().world = Some(member);
            } else if let Some(asset) = asset_prefix(&lower, STREAM) {
                assets.entry(asset.to_owned()).or_default().mesh = Some(member);
            } else if let Some(asset) = asset_prefix(&lower, PACKED_STREAM) {
                assets.entry(asset.to_owned()).or_default().packed = Some(member);
            } else {
                match classify_blob(&lower) {
                    Some(BlobKind::Sab | BlobKind::SabHistory) => {
                        let asset = lower
                            .split_once(".blobparts/")
                            .and_then(|(dir, _)| dir.rsplit_once('/'))
                            .map_or("", |(prefix, _)| prefix);
                        brep_assets.insert(asset.to_owned());
                    }
                    Some(_) => complete = false,
                    None => {}
                }
            }
        }
        saw_graphics |= !assets.is_empty();
        if !complete
            || assets.is_empty()
            || brep_assets.iter().any(|asset| !assets.contains_key(asset))
        {
            complete = false;
            return Ok(());
        }
        let single_asset = assets.len() == 1;
        let palettes = ogs_protein::read(archive);
        for (asset, graphics) in assets {
            let world = graphics.world.ok_or("Fusion OGS world is missing")?;
            let world_bytes = archive.read(world, budget).map_err(stop_message)?;
            let packed = graphics.packed.is_some();
            if packed && !design.is_empty() {
                if !single_asset {
                    return Err(
                        "unsupported Fusion package with multiple cached assets per design".into(),
                    );
                }
                packed_designs.insert(design.to_owned());
            }
            if !packed
                && !design.is_empty()
                && brep_assets.is_empty()
                && single_asset
                && ogs_world::tags(&world_bytes, "Body").next().is_none()
            {
                ogs_package::check_assembly_world(&world_bytes).map_err(stop_message)?;
                if assembly.replace(design.to_owned()).is_some() {
                    return Err("multiple Fusion assembly roots are unsupported".into());
                }
                continue;
            }
            let mesh = graphics
                .packed
                .or(graphics.mesh)
                .ok_or("Fusion OGS mesh stream is missing")?;
            let mesh_bytes = archive.read(mesh, budget).map_err(stop_message)?;
            ogs_world::append(
                &world_bytes,
                &mesh_bytes,
                packed,
                &mut scene,
                |scene, ordinal, first, first_vertex, material| {
                    if let Some(rgb) = material
                        .as_ref()
                        .and_then(|id| palettes.get(&asset)?.get(id).copied().flatten())
                    {
                        colors.push((first_vertex..scene.vertex_count(), rgb));
                    }
                    let id = unique_id(
                        &mut ids,
                        &make_id(design, &world.name, &format!("body-{ordinal}")),
                    );
                    let mut properties = Map::new();
                    let source = if packed {
                        "fusion_mesh_display_tessellation"
                    } else {
                        "ogs_display_tessellation"
                    };
                    properties.insert("source".into(), Value::from(source));
                    properties.insert(
                        "blob_path".into(),
                        Value::from(truncate_chars(&world.name, 4096)),
                    );
                    if !design.is_empty() {
                        properties
                            .insert("design".into(), Value::from(truncate_chars(design, 4096)));
                    }
                    scene.object(id, format!("Body {}", ordinal + 1), first, None, properties)
                },
            )?;
        }
        Ok(())
    });
    saw_graphics.then(|| {
        result?;
        if !complete {
            return Err("Fusion archive mixes unsupported or uncached designs".into());
        }
        if let Some(root) = assembly {
            if design_count != 2 || packed_designs.len() != 1 {
                return Err(
                    "only a single identity-placed Fusion package reference is supported".into(),
                );
            }
            let part = packed_designs.first().expect("checked part count");
            ogs_package::check_package(bytes, &mut budget, &root, part)?;
        } else if !packed_designs.is_empty() {
            return Err("Fusion package placements are unsupported".into());
        } else if design_count > 1 {
            scene.warn(ARCHIVE_WARNING);
        }
        apply_colors(&mut scene, &colors);
        scene.finish()
    })
}

fn asset_prefix<'a>(lower: &'a str, member: &str) -> Option<&'a str> {
    let prefix = lower.strip_suffix(member)?;
    if prefix.is_empty() {
        Some(prefix)
    } else {
        prefix.strip_suffix('/')
    }
}

fn apply_colors(scene: &mut Scene, colors: &[(Range<usize>, ogs_protein::Rgb)]) {
    if colors.is_empty() {
        return;
    }
    scene.geometry.vertex_colors = vec![1.0; scene.vertex_count() * 3];
    for (range, rgb) in colors {
        for vertex in
            scene.geometry.vertex_colors[range.start * 3..range.end * 3].chunks_exact_mut(3)
        {
            vertex.copy_from_slice(rgb);
        }
    }
    struct Space(usize);
    impl Write for Space {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 = self
                .0
                .checked_sub(bytes.len())
                .ok_or_else(|| io::Error::other("scene exceeds the JSON limit"))?;
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    if serde_json::to_writer(Space(MAX_JSON), scene).is_err() {
        scene.geometry.vertex_colors.clear();
    }
}
