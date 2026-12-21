use super::*;
#[derive(Default, Debug)]
pub(super) struct Counts {
    pub(super) total: usize,
    pub(super) eligible: usize,
    pub(super) missing_vertex: usize,
    pub(super) no_match: usize,
    pub(super) ambiguous: usize,
    pub(super) retained: usize,
    pub(super) forward: usize,
    pub(super) reversed: usize,
    pub(super) same_index: usize,
    pub(super) separation: Histogram,
}

impl Counts {
    pub(super) fn matched(&mut self, reversed: bool, same_index: bool, separation: Option<u8>) {
        self.retained += 1;
        self.reversed += usize::from(reversed);
        self.forward += usize::from(!reversed);
        self.same_index += usize::from(same_index);
        if let Some(separation) = separation {
            self.separation[separation as usize] += 1;
        }
    }

    pub(super) fn merge(&mut self, other: &Self) {
        let Counts {
            total,
            eligible,
            missing_vertex,
            no_match,
            ambiguous,
            retained,
            forward,
            reversed,
            same_index,
            separation,
        } = other;
        self.total += total;
        self.eligible += eligible;
        self.missing_vertex += missing_vertex;
        self.no_match += no_match;
        self.ambiguous += ambiguous;
        self.retained += retained;
        self.forward += forward;
        self.reversed += reversed;
        self.same_index += same_index;
        for (sum, count) in self.separation.iter_mut().zip(separation) {
            *sum += count;
        }
    }

    pub(super) fn report(&self, label: &str, with_precision: bool, report: &dyn Fn(&str)) {
        report(&format!(
            "{label}: total={} eligible={} missing_vertex={} eligible_no_match={} eligible_ambiguous={} retained={} forward={} reversed={} same_face_label={}",
            self.total, self.eligible, self.missing_vertex, self.no_match, self.ambiguous,
            self.retained, self.forward, self.reversed, self.same_index
        ));
        if with_precision {
            report(&precision::summary(label, &self.separation));
        }
    }
}

#[derive(Default)]
pub(super) struct Stats {
    pub(super) overall: Counts,
    pub(super) internal: Counts,
    pub(super) boundary: Counts,
    pub(super) deflector: Counts,
    pub(super) base_duplicate_keys: usize,
    pub(super) base_duplicate_faces: usize,
    pub(super) target_duplicate_keys: usize,
    pub(super) target_duplicate_faces: usize,
    pub(super) target_internal_to_boundary: usize,
    pub(super) target_boundary_to_internal: usize,
    pub(super) boundary_same_patch: usize,
    pub(super) boundary_different_patch: usize,
}

impl Stats {
    pub(super) fn counts(&mut self, target: &Mesh, face: usize, action: impl Fn(&mut Counts)) {
        action(&mut self.overall);
        if face < target.incidence.internal {
            action(&mut self.internal);
        } else {
            action(&mut self.boundary);
            if target.patch(face) == Some(DEFLECTOR) {
                action(&mut self.deflector);
            }
        }
    }

    /// Add a task's counts. Sums do not depend on how the work was split.
    pub(super) fn merge(&mut self, other: &Self) {
        let Stats {
            overall,
            internal,
            boundary,
            deflector,
            base_duplicate_keys,
            base_duplicate_faces,
            target_duplicate_keys,
            target_duplicate_faces,
            target_internal_to_boundary,
            target_boundary_to_internal,
            boundary_same_patch,
            boundary_different_patch,
        } = other;
        self.overall.merge(overall);
        self.internal.merge(internal);
        self.boundary.merge(boundary);
        self.deflector.merge(deflector);
        self.base_duplicate_keys += base_duplicate_keys;
        self.base_duplicate_faces += base_duplicate_faces;
        self.target_duplicate_keys += target_duplicate_keys;
        self.target_duplicate_faces += target_duplicate_faces;
        self.target_internal_to_boundary += target_internal_to_boundary;
        self.target_boundary_to_internal += target_boundary_to_internal;
        self.boundary_same_patch += boundary_same_patch;
        self.boundary_different_patch += boundary_different_patch;
    }

    pub(super) fn report(&self, with_precision: bool, report: &dyn Fn(&str)) {
        self.overall.report("target_faces", with_precision, report);
        self.internal
            .report("target_internal_faces", with_precision, report);
        self.boundary
            .report("target_boundary_faces", with_precision, report);
        self.deflector
            .report("target_deflector_faces", with_precision, report);
        report(&format!(
            "duplicate_canonical_cycles: base_keys={} base_faces={} eligible_target_keys={} eligible_target_faces={}",
            self.base_duplicate_keys, self.base_duplicate_faces, self.target_duplicate_keys,
            self.target_duplicate_faces
        ));
        report(&format!(
            "retained_patch_classification: same_patch={} different_patch={} target_internal_to_base_boundary={} target_boundary_to_base_internal={}",
            self.boundary_same_patch, self.boundary_different_patch,
            self.target_internal_to_boundary, self.target_boundary_to_internal
        ));
    }
}
