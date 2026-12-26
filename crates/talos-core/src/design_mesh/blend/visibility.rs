use super::super::Result;
use super::archive::{Archive, Record};
use std::collections::HashSet;

const HIDE_IN_VIEWPORTS: u32 = 1;
const VISIBLE_280: u32 = 1 << 1;
const VISIBLE_IN_VIEW_LAYER: u32 = 1 << 4;

pub(super) struct Visibility {
    shown: Option<HashSet<u64>>,
}

impl Visibility {
    pub fn read(archive: &Archive<'_>) -> Self {
        let shown = (archive.version >= 280)
            .then(|| Self::saved_view_layer(archive).ok())
            .flatten();
        Self { shown }
    }

    fn saved_view_layer(archive: &Archive<'_>) -> Result<HashSet<u64>> {
        let visible = if archive.version == 280 {
            VISIBLE_280
        } else {
            VISIBLE_IN_VIEW_LAYER
        };
        let global = archive
            .blocks
            .iter()
            .find(|block| &block.code == b"GLOB")
            .ok_or("missing Blender file settings")?;
        let global = archive.record(*global, "FileGlobal")?;
        let scene = archive.resolve(global.pointer(&["curscene"])?, b"SC\0\0")?;
        let layer = archive
            .record(scene, "Scene")?
            .record_at(global.pointer(&["cur_view_layer"])?, "ViewLayer")?;
        let mut shown = HashSet::new();
        let mut visited = HashSet::new();
        let mut next = layer.substruct("object_bases")?.pointer(&["first"])?;
        while next != 0 {
            if !visited.insert(next) {
                return Err("circular Blender view layer".into());
            }
            let base = layer.record_at(next, "Base")?;
            if base.uint("flag")? & visible != 0 {
                shown.insert(base.pointer(&["object"])?);
            }
            next = base.pointer(&["next"])?;
        }
        Ok(shown)
    }

    pub fn hides(&self, address: u64, object: Record<'_, '_>) -> bool {
        let disabled = ["restrictflag", "visibility_flag"]
            .into_iter()
            .filter(|name| object.has(name))
            .any(|name| {
                object
                    .uint(name)
                    .is_ok_and(|flags| flags & HIDE_IN_VIEWPORTS != 0)
            });
        disabled
            || self
                .shown
                .as_ref()
                .is_some_and(|shown| !shown.contains(&address))
    }
}
