use super::super::{MAX_TRIANGLES, MAX_VERTICES};
use super::bms::{
    emit_raw, fallback_primitive, get_cached, obj_props, parse_bms, parse_color_list,
};
use super::brep::{parse_brep, BrepShape};
use super::{mul, Assembly, FcObject, FcStyle, Mat4, Tessellate, DEFAULT_COLOR, IDENTITY};

pub(super) struct LoadedBrep {
    pub shape: BrepShape,
    candidate: bool,
    tessellated: bool,
}

fn load_brep(bytes: &[u8], tessellate: Option<&mut Tessellate<'_>>) -> Result<LoadedBrep, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "BRep is not UTF-8")?;
    let mut shape = parse_brep(text)?;
    let header = text
        .lines()
        .filter(|line| !line.is_empty())
        .find(|line| *line != "DBRep_DrawableShape");
    let candidate = shape.triangulations.is_empty()
        && shape.face_count > 0
        && header.is_some_and(|line| line.starts_with("CASCADE Topology V"));
    let mut tessellated = false;
    if let Some(tessellate) = tessellate.filter(|_| candidate) {
        let faces = tessellate(bytes)?;
        let (mut vertices, mut triangles) = (0, 0);
        for (ord, (vs, ts)) in faces.into_iter().enumerate() {
            vertices += vs.len();
            triangles += ts.len();
            if vertices > MAX_VERTICES
                || triangles > MAX_TRIANGLES
                || ts.iter().flatten().any(|&i| i as usize >= vs.len())
            {
                return Err(
                    "OpenCascade BRep mesh exceeds scene bounds or has invalid indices".into(),
                );
            }
            if !ts.is_empty() {
                shape.triangulations.push((vs, ts));
                shape
                    .faces
                    .push((ord, shape.triangulations.len(), IDENTITY, false));
            }
        }
        tessellated = !shape.faces.is_empty();
    }
    Ok(LoadedBrep {
        shape,
        candidate,
        tessellated,
    })
}

impl Assembly<'_, '_, '_> {
    pub(super) fn emit_obj(
        &mut self,
        obj: &FcObject,
        brep_m: Mat4,
        local_m: Mat4,
        st: &FcStyle,
        id: &str,
    ) -> Result<bool, String> {
        let base = st.shape_color.unwrap_or(DEFAULT_COLOR);
        if let Some(file) = obj.shape_file.clone() {
            let was_new = !self.breps.contains_key(&file);
            let loaded = get_cached(
                self.archive,
                self.budget,
                &mut self.breps,
                self.scene,
                &mut self.warn_count,
                &file,
                "shape",
                |b| load_brep(&b, self.tessellate.as_deref_mut()),
            );
            if was_new && loaded.is_some_and(|s| s.shape.fallback_used) {
                self.warn("FreeCAD BRep lacked face bindings; emitted all triangulations.");
            }
            if let Some(Some(LoadedBrep {
                shape,
                candidate,
                tessellated,
            })) = self.breps.get(&file)
            {
                self.has_analytic_brep |= *candidate;
                let colors = st.diffuse_color_file.as_deref().and_then(|f| {
                    get_cached(
                        self.archive,
                        self.budget,
                        &mut self.colors,
                        self.scene,
                        &mut self.warn_count,
                        f,
                        "colors",
                        |b| parse_color_list(&b),
                    )
                });
                let first = self.scene.triangle_count();
                for &(ord, tri_idx, fmat, rev) in &shape.faces {
                    let (vs, ts) = &shape.triangulations[tri_idx - 1];
                    let col = match colors.map(Vec::as_slice) {
                        Some([s]) => *s,
                        Some(l) if !l.is_empty() => l[ord.min(l.len() - 1)],
                        _ => base,
                    };
                    emit_raw(self.scene, vs, ts, mul(brep_m, fmat), rev, col)?;
                }
                if self.scene.triangle_count() > first {
                    let mut p = obj_props(self.doc, obj, Some(&file));
                    if *tessellated {
                        self.scene.provenance =
                            "FreeCAD OpenCascade BRep tessellation and document scene";
                        p.insert("geometry_source".into(), "opencascade_brep".into());
                    }
                    p.insert("face_count".into(), (shape.face_count as u64).into());
                    return self.record(obj, id, first, p).map(|_| true);
                }
            }
        }
        if let Some(file) = obj.mesh_file.clone() {
            if let Some(m) = get_cached(
                self.archive,
                self.budget,
                &mut self.meshes,
                self.scene,
                &mut self.warn_count,
                &file,
                "mesh",
                |b| parse_bms(&b),
            ) {
                let first = self.scene.triangle_count();
                emit_raw(self.scene, &m.vertices, &m.triangles, local_m, false, base)?;
                if self.scene.triangle_count() > first {
                    return self
                        .record(obj, id, first, obj_props(self.doc, obj, Some(&file)))
                        .map(|_| true);
                }
            }
        }
        if let Some((vs, ts, partial)) = fallback_primitive(&obj.kind, &obj.params) {
            if partial {
                self.warn("FreeCAD partial revolution primitive was approximated as a full solid.");
            }
            self.warn(
                "FreeCAD primitive fallback geometry was used without cached BRep triangulation.",
            );
            let first = self.scene.triangle_count();
            emit_raw(self.scene, &vs, &ts, local_m, false, base)?;
            if self.scene.triangle_count() > first {
                let mut p = obj_props(self.doc, obj, None);
                p.insert("geometry_source".into(), "parametric_fallback".into());
                return self.record(obj, id, first, p).map(|_| true);
            }
        }
        Ok(false)
    }
}
