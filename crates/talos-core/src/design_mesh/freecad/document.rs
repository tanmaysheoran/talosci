use std::collections::HashMap;

use super::super::geom::{from_translation_quat, mul, Mat4, IDENTITY};
use super::super::MAX_OBJECTS;
use super::bms::unpack_rgba;
use crate::formats::container::xml::{Event, Reader};
use crate::formats::input::{Budget, Stop};

const MAX_DECLARED: usize = MAX_OBJECTS * 4;
const MAX_GROUP_LINKS: usize = 16_384;
const MAX_TEXT: usize = 512;

#[derive(Default)]
pub(super) struct FcDocument {
    pub schema_version: Option<String>,
    pub program_version: Option<String>,
    pub order: Vec<String>,
    pub objects: HashMap<String, FcObject>,
    pub has_scripted: bool,
    pub has_external_links: bool,
    pub warnings: Vec<String>,
}

pub(super) struct FcObject {
    pub name: String,
    pub kind: String,
    pub label: Option<String>,
    pub placement: Mat4,
    pub scale: f64,
    pub scale_vec: [f64; 3],
    pub shape_file: Option<String>,
    pub mesh_file: Option<String>,
    pub group: Vec<String>,
    pub tip: Option<String>,
    pub linked_object: Option<String>,
    pub params: HashMap<String, f64>,
    pub style: FcStyle,
}

#[derive(Clone)]
pub(super) struct FcStyle {
    pub visible: bool,
    pub shape_color: Option<[f32; 3]>,
    pub diffuse_color_file: Option<String>,
}

impl Default for FcStyle {
    fn default() -> Self {
        Self {
            visible: true,
            shape_color: None,
            diffuse_color_file: None,
        }
    }
}

impl FcObject {
    fn new(name: String) -> Self {
        Self {
            name,
            kind: String::new(),
            label: None,
            placement: IDENTITY,
            scale: 1.0,
            scale_vec: [1.0, 1.0, 1.0],
            shape_file: None,
            mesh_file: None,
            group: Vec::new(),
            tip: None,
            linked_object: None,
            params: HashMap::new(),
            style: FcStyle::default(),
        }
    }

    pub(super) fn link_transform(&self) -> Mat4 {
        let [x, y, z] = self.scale_vec.map(|v| self.scale * v);
        let sm = [
            [x, 0.0, 0.0, 0.0],
            [0.0, y, 0.0, 0.0],
            [0.0, 0.0, z, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        mul(self.placement, sm)
    }

    pub(super) fn style_with(&self, ov: Option<&FcStyle>) -> FcStyle {
        match ov {
            None => self.style.clone(),
            Some(o) => FcStyle {
                visible: o.visible,
                shape_color: o.shape_color.or(self.style.shape_color),
                diffuse_color_file: o
                    .diffuse_color_file
                    .clone()
                    .or_else(|| self.style.diffuse_color_file.clone()),
            },
        }
    }
}

impl FcDocument {
    fn ensure_obj(&mut self, name: &str) -> Option<&mut FcObject> {
        if !self.objects.contains_key(name) {
            if self.objects.len() >= MAX_DECLARED {
                return None;
            }
            self.order.push(name.to_string());
            self.objects
                .insert(name.to_string(), FcObject::new(name.to_string()));
        }
        self.objects.get_mut(name)
    }

    pub(super) fn apply_gui_styles(&mut self, styles: &HashMap<String, FcStyle>) {
        for (name, gui) in styles {
            if let Some(obj) = self.objects.get_mut(name) {
                obj.style.visible = gui.visible;
                obj.style.shape_color = gui.shape_color.or(obj.style.shape_color);
                if gui.diffuse_color_file.is_some() {
                    obj.style.diffuse_color_file = gui.diffuse_color_file.clone();
                }
            }
        }
    }
}

fn walk_xml(
    xml: &str,
    budget: &Budget,
    mut on_event: impl FnMut(&[String], &Event) -> Result<(), String>,
) -> Result<(), String> {
    let mut reader = Reader::new(xml);
    let mut path = Vec::new();
    while let Some(ev) = reader.next(budget).map_err(|s| format_stop(&s))? {
        match &ev {
            Event::Start { name, .. } => {
                on_event(&path, &ev)?;
                path.push(name.clone());
            }
            Event::End { .. } => {
                path.pop();
                on_event(&path, &ev)?;
            }
            Event::Text(_) => {}
        }
    }
    Ok(())
}

pub(super) fn parse_document(xml: &str, budget: &Budget) -> Result<FcDocument, String> {
    let mut doc = FcDocument::default();
    let (mut cur_obj, mut cur_prop, mut seen_root) = (None::<String>, String::new(), false);
    walk_xml(xml, budget, |path, ev| {
        match ev {
            Event::Start { name, .. } => {
                if path.is_empty() {
                    if name != "Document" {
                        return Err("Document.xml root is not Document".into());
                    }
                    seen_root = true;
                    doc.schema_version = ev.attribute("SchemaVersion").map(trim_text);
                    doc.program_version = ev.attribute("ProgramVersion").map(trim_text);
                }
                let attr = |k| ev.attribute(k).unwrap_or_default();
                match (path.last().map(String::as_str), name.as_str()) {
                    (Some("Objects"), "Object") => {
                        let kind = trim_text(attr("type"));
                        doc.has_scripted |=
                            kind == "App::FeaturePython" || kind.ends_with("::FeaturePython");
                        if !attr("name").is_empty() {
                            if let Some(o) = doc.ensure_obj(attr("name")) {
                                o.kind = kind;
                            }
                        }
                    }
                    (Some("ObjectData"), "Object") => {
                        let n = attr("name");
                        cur_obj =
                            (!n.is_empty() && doc.ensure_obj(n).is_some()).then(|| n.to_string());
                    }
                    (Some("Properties"), "Property") => {
                        cur_prop = attr("name").to_string();
                        doc.has_scripted |= attr("type").contains("PropertyPythonObject");
                    }
                    (Some("Property"), "Python") => doc.has_scripted = true,
                    (Some("Property"), "XLink") => doc.has_external_links = true,
                    (p, t) => {
                        if let Some(o) = cur_obj.as_deref().and_then(|n| doc.objects.get_mut(n)) {
                            apply_prop(o, p, t, &cur_prop, ev);
                        }
                    }
                }
            }
            Event::End { name } => {
                if name == "Object" && path.last().map(String::as_str) == Some("ObjectData") {
                    cur_obj = None;
                } else if name == "Property" {
                    cur_prop.clear();
                }
            }
            Event::Text(_) => {}
        }
        Ok(())
    })?;
    seen_root
        .then_some(doc)
        .ok_or_else(|| "Document.xml is empty".into())
}

fn apply_prop(o: &mut FcObject, parent: Option<&str>, tag: &str, prop: &str, ev: &Event) {
    let a = |k| ev.attribute(k).unwrap_or_default();
    let ne = |k| Some(a(k)).filter(|v| !v.is_empty()).map(str::to_string);
    match (parent, tag, prop) {
        (Some("Property"), "String", "Label") => o.label = ne("value").map(|v| trim_text(&v)),
        (Some("Property"), "PropertyPlacement", "Placement") => {
            let p = ["Px", "Py", "Pz"].map(|k| pf(a(k)).unwrap_or(0.0));
            let q = ["Q0", "Q1", "Q2", "Q3"]
                .map(|k| pf(a(k)).unwrap_or(if k == "Q3" { 1.0 } else { 0.0 }));
            o.placement = from_translation_quat(p, q);
        }
        (Some("Property"), "Part", "Shape") => o.shape_file = ne("file").or(o.shape_file.take()),
        (Some("Property"), "Mesh", "Mesh") => o.mesh_file = ne("file").or(o.mesh_file.take()),
        (Some("Property"), "Link", "Tip") => o.tip = ne("value").or(o.tip.take()),
        (Some("Property"), "Link", "LinkedObject") => {
            o.linked_object = ne("value").or(o.linked_object.take());
        }
        (Some("LinkList"), "Link", "Group") if o.group.len() < MAX_GROUP_LINKS => {
            o.group.extend(ne("value"));
        }
        (Some("Property"), "Float", "Scale") => {
            if let Some(v) = pf(a("value")) {
                o.scale = v;
            }
        }
        (Some("Property"), "Float", p) if is_prim_param(p) => {
            if let Some(v) = pf(a("value")) {
                o.params.insert(p.to_string(), v);
            }
        }
        (Some("Property"), "PropertyVector", "ScaleVector") => {
            o.scale_vec = ["valueX", "valueY", "valueZ"].map(|k| pf(a(k)).unwrap_or(1.0));
        }
        (Some("Property"), t, p) => apply_style(&mut o.style, t, p, ev),
        _ => {}
    }
}

pub(super) fn parse_gui_document(
    xml: &str,
    budget: &Budget,
) -> Result<HashMap<String, FcStyle>, String> {
    let (mut styles, mut cur_vp, mut cur_prop) = (
        HashMap::<String, FcStyle>::new(),
        None::<String>,
        String::new(),
    );
    walk_xml(xml, budget, |path, ev| {
        match ev {
            Event::Start { name, .. } => {
                let a = |k| ev.attribute(k).unwrap_or_default();
                match (path.last().map(String::as_str), name.as_str()) {
                    (Some("ViewProviderData"), "ViewProvider") => {
                        let n = a("name");
                        cur_vp = (!n.is_empty() && styles.len() < MAX_DECLARED).then(|| {
                            styles.entry(n.to_string()).or_default();
                            n.to_string()
                        });
                    }
                    (Some("Properties"), "Property") => cur_prop = a("name").to_string(),
                    (Some("Property"), tag) => {
                        if let Some(vp) = cur_vp.as_deref().and_then(|n| styles.get_mut(n)) {
                            apply_style(vp, tag, &cur_prop, ev);
                        }
                    }
                    _ => {}
                }
            }
            Event::End { name } => {
                if name == "ViewProvider" {
                    cur_vp = None;
                } else if name == "Property" {
                    cur_prop.clear();
                }
            }
            Event::Text(_) => {}
        }
        Ok(())
    })?;
    Ok(styles)
}

fn apply_style(st: &mut FcStyle, tag: &str, prop: &str, ev: &Event) {
    let val = ev.attribute("value").unwrap_or_default();
    match (tag, prop) {
        ("Bool", "Visibility") => st.visible = !val.eq_ignore_ascii_case("false") && val != "0",
        ("PropertyColor", "ShapeColor") => {
            st.shape_color = val
                .trim()
                .parse::<u32>()
                .ok()
                .map(unpack_rgba)
                .or(st.shape_color)
        }
        ("ColorList", "DiffuseColor") => {
            let f = ev.attribute("file").unwrap_or_default();
            if !f.is_empty() {
                st.diffuse_color_file = Some(f.to_string());
            }
        }
        _ => {}
    }
}

fn pf(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn is_prim_param(n: &str) -> bool {
    matches!(
        n,
        "Length"
            | "Width"
            | "Height"
            | "Radius"
            | "Radius1"
            | "Radius2"
            | "Angle"
            | "Angle1"
            | "Angle2"
            | "Angle3"
    )
}

pub(super) fn trim_text(value: &str) -> String {
    value.chars().take(MAX_TEXT).collect()
}

pub(super) fn format_stop(stop: &Stop) -> String {
    match stop {
        Stop::Limit(m) | Stop::Invalid(m) | Stop::Unsupported(m) => m.clone(),
    }
}
