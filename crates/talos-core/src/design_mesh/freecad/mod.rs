mod bms;
mod brep;
mod document;
mod emit;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use super::geom::{mul, Mat4, IDENTITY};
use super::{Scene, MAX_INPUT};
use crate::formats::container::xml::decode;
use crate::formats::container::zip::Archive;
use crate::formats::input::Budget;
use bms::{archive_limits, push_warn, BmsMesh};
use document::{
    format_stop, parse_document, parse_gui_document, trim_text, FcDocument, FcObject, FcStyle,
};
use emit::LoadedBrep;

const DEFAULT_COLOR: [f32; 3] = [0.72, 0.74, 0.78];
const MAX_DEPTH: usize = 32;

#[derive(Clone)]
struct Frame<'a> {
    mat: Mat4,
    ov: Option<&'a FcStyle>,
    prefix: Option<String>,
    force_vis: bool,
    depth: usize,
}

impl<'a> Frame<'a> {
    fn child(&self, mat: Mat4, id: &str, ov: Option<&'a FcStyle>, force_vis: bool) -> Self {
        Self {
            mat,
            ov,
            prefix: Some(id.to_string()),
            force_vis,
            depth: self.depth + 1,
        }
    }
}

/// Extract a bounded static engineering scene from a FreeCAD document archive.
pub fn scene(bytes: &[u8]) -> Result<Value, String> {
    scene_with_tessellator(bytes, None)
}

/// One OpenCascade face mesh, including its saved BRep location and winding.
pub type TessellatedFace = (Vec<[f64; 3]>, Vec<[u32; 3]>);

/// Callback for meshing a validated internal BRep member.
pub type Tessellate<'a> = dyn FnMut(&[u8]) -> Result<Vec<TessellatedFace>, String> + 'a;

/// Extract a scene, tessellating selected analytic BReps with the supplied callback.
pub fn scene_with_tessellator<'t>(
    bytes: &[u8],
    tessellate: Option<&'t mut Tessellate<'t>>,
) -> Result<Value, String> {
    if bytes.len() > MAX_INPUT {
        return Err("FreeCAD archive exceeds input size limit".into());
    }
    let limits = archive_limits();
    let mut budget = Budget::new(&limits);
    let archive = Archive::open(bytes, &mut budget).map_err(|s| format_stop(&s))?;
    let doc_m = archive.file("Document.xml").ok_or("missing Document.xml")?;
    let doc_b = archive
        .read(doc_m, &mut budget)
        .map_err(|s| format_stop(&s))?;
    let mut doc = parse_document(&decode(&doc_b).map_err(|s| format_stop(&s))?, &budget)?;
    if let Some(gui) = archive.file("GuiDocument.xml") {
        let res = archive
            .read(gui, &mut budget)
            .and_then(|b| decode(&b))
            .map_err(|s| format_stop(&s));
        match res.and_then(|t| parse_gui_document(&t, &budget)) {
            Ok(styles) => doc.apply_gui_styles(&styles),
            Err(e) => doc.warnings.push(format!("GuiDocument.xml skipped: {e}")),
        }
    }
    let mut scene = Scene::new(
        "FreeCAD cached BRep triangulation and document scene",
        Some("mm"),
    )
    .with_up_axis("z");
    let mut ctx = Assembly {
        archive: &archive,
        budget: &mut budget,
        doc: &doc,
        scene: &mut scene,
        breps: HashMap::new(),
        tessellate,
        has_analytic_brep: false,
        meshes: HashMap::new(),
        colors: HashMap::new(),
        used_ids: HashSet::new(),
        warn_count: 0,
    };
    if archive.members.iter().any(|m| m.blocked.is_some()) {
        ctx.warn("Archive contains an unsafe member path that was not opened.");
    }
    if doc.has_scripted {
        ctx.warn("FreeCAD scripted objects were not executed; cached geometry is displayed when available.");
    }
    if doc.has_external_links {
        ctx.warn("External FreeCAD document links are not opened.");
    }
    for msg in &doc.warnings {
        ctx.warn(msg);
    }
    let owned: HashSet<String> = doc
        .objects
        .values()
        .flat_map(|o| {
            o.group.iter().chain(
                (o.kind == "PartDesign::Body")
                    .then_some(o.tip.as_ref())
                    .flatten(),
            )
        })
        .cloned()
        .collect();
    let mut visiting = HashSet::new();
    let root = Frame {
        mat: IDENTITY,
        ov: None,
        prefix: None,
        force_vis: false,
        depth: 0,
    };
    for name in &doc.order {
        if !owned.contains(name) {
            ctx.visit(name, root.clone(), &mut visiting)?;
        }
    }
    if !ctx.scene.has_geometry() {
        if ctx.has_analytic_brep {
            return Err("no_3d_geometry: FreeCAD analytic BRep produced no triangles".into());
        }
        return Err(
            "no_3d_geometry: FreeCAD document contains no cached 3D shapes or supported primitives"
                .into(),
        );
    }
    scene.finish()
}

struct Assembly<'a, 'b, 't> {
    archive: &'a Archive<'a>,
    budget: &'b mut Budget<'a>,
    doc: &'a FcDocument,
    scene: &'b mut Scene,
    breps: HashMap<String, Option<LoadedBrep>>,
    tessellate: Option<&'t mut Tessellate<'t>>,
    has_analytic_brep: bool,
    meshes: HashMap<String, Option<BmsMesh>>,
    colors: HashMap<String, Option<Vec<[f32; 3]>>>,
    used_ids: HashSet<String>,
    warn_count: usize,
}

impl Assembly<'_, '_, '_> {
    fn warn(&mut self, msg: &str) {
        push_warn(self.scene, &mut self.warn_count, msg);
    }

    fn unique_id(&mut self, raw: &str) -> String {
        let base: String = if raw.is_empty() { "object" } else { raw }
            .chars()
            .take(500)
            .collect();
        if self.used_ids.insert(base.clone()) {
            return base;
        }
        (2usize..)
            .map(|n| format!("{base}_{n}"))
            .find(|c| self.used_ids.insert(c.clone()))
            .unwrap()
    }

    fn visit(&mut self, name: &str, f: Frame<'_>, vis: &mut HashSet<String>) -> Result<(), String> {
        if f.depth > MAX_DEPTH || !vis.insert(name.to_string()) {
            return Ok(());
        }
        let Some(obj) = self.doc.objects.get(name) else {
            vis.remove(name);
            return Ok(());
        };
        if !f.force_vis && !obj.style.visible {
            vis.remove(name);
            return Ok(());
        }
        let id = f
            .prefix
            .as_deref()
            .map_or_else(|| obj.name.clone(), |p| format!("{p}::{}", obj.name));
        let (style, local) = (obj.style_with(f.ov), mul(f.mat, obj.placement));
        match obj.kind.as_str() {
            "App::Part" => {
                for c in &obj.group {
                    self.visit(c, f.child(local, &id, None, false), vis)?;
                }
            }
            "App::DocumentObjectGroup" => {
                for c in &obj.group {
                    self.visit(c, f.child(f.mat, &id, None, false), vis)?;
                }
            }
            "App::Link" => {
                if let Some(t) = &obj.linked_object {
                    let ov = (style.shape_color.is_some() || style.diffuse_color_file.is_some())
                        .then_some(&style);
                    self.visit(
                        t,
                        f.child(mul(f.mat, obj.link_transform()), &id, ov, true),
                        vis,
                    )?;
                }
            }
            "PartDesign::Body" => {
                if !self.emit_obj(obj, f.mat, local, &style, &id)? {
                    match &obj.tip {
                        Some(tip) => self.visit(tip, f.child(local, &id, None, true), vis)?,
                        None => {
                            for c in &obj.group {
                                self.visit(c, f.child(local, &id, None, false), vis)?;
                            }
                        }
                    }
                }
            }
            _ => {
                self.emit_obj(obj, f.mat, local, &style, &id)?;
            }
        }
        vis.remove(name);
        Ok(())
    }

    fn record(
        &mut self,
        obj: &FcObject,
        raw_id: &str,
        first: usize,
        props: Map<String, Value>,
    ) -> Result<(), String> {
        let id = self.unique_id(raw_id);
        self.scene.object(
            id,
            trim_text(obj.label.as_deref().unwrap_or(&obj.name)),
            first,
            None,
            props,
        )
    }
}
