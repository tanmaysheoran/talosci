use std::path::Path;

use super::*;

#[pymethods]
impl NativeRepo {
    #[pyo3(signature = (branch_or_rev, strategy="default", author=None))]
    fn merge_v2_json(
        &self,
        py: Python<'_>,
        branch_or_rev: &str,
        strategy: &str,
        author: Option<&str>,
    ) -> PyResult<String> {
        py.allow_threads(|| self.call_json(|r| r.merge_v2(branch_or_rev, author, strategy)))
    }

    #[pyo3(signature = (abort=false))]
    fn finish_merge_v2_json(&self, py: Python<'_>, abort: bool) -> PyResult<String> {
        py.allow_threads(|| self.call_json(|r| r.finish_merge_v2(abort)))
    }

    fn mesh_policy_digest(&self) -> PyResult<String> {
        self.call_hex(|r| r.config().merge.mesh.policy_digest())
    }

    fn pending_mesh_merge_json(&self) -> PyResult<String> {
        self.call_json(|r| r.pending_mesh_merge())
    }

    #[pyo3(signature = (group_key, cursor=None, limit=100))]
    fn mesh_merge_regions_json(
        &self,
        group_key: &str,
        cursor: Option<usize>,
        limit: usize,
    ) -> PyResult<String> {
        self.call_json(|r| r.mesh_merge_regions(group_key, cursor, limit))
    }

    fn mesh_merge_region_json(&self, group_key: &str, region_id: &str) -> PyResult<String> {
        self.call_json(|r| r.mesh_merge_region(group_key, region_id))
    }

    #[pyo3(signature = (group_key, side="result", max_triangles=20000))]
    fn mesh_merge_preview_json(
        &self,
        py: Python<'_>,
        group_key: &str,
        side: &str,
        max_triangles: usize,
    ) -> PyResult<String> {
        py.allow_threads(|| {
            self.call_json(|r| r.mesh_merge_preview(group_key, side, max_triangles))
        })
    }

    #[pyo3(signature = (group_key, region_id, choice, expected_generation=None, actor=None, request_id=None))]
    #[allow(clippy::too_many_arguments)]
    fn resolve_mesh_region_json(
        &self,
        py: Python<'_>,
        group_key: &str,
        region_id: &str,
        choice: &str,
        expected_generation: Option<i64>,
        actor: Option<&str>,
        request_id: Option<&str>,
    ) -> PyResult<String> {
        py.allow_threads(|| {
            self.call_json(|r| {
                r.resolve_mesh_region(
                    group_key,
                    region_id,
                    choice,
                    expected_generation,
                    actor,
                    request_id,
                )
            })
        })
    }

    #[pyo3(signature = (group_key, side, expected_generation=None, actor=None, request_id=None))]
    fn resolve_mesh_whole_group_json(
        &self,
        py: Python<'_>,
        group_key: &str,
        side: &str,
        expected_generation: Option<i64>,
        actor: Option<&str>,
        request_id: Option<&str>,
    ) -> PyResult<String> {
        py.allow_threads(|| {
            self.call_json(|r| {
                r.resolve_mesh_whole_group(group_key, side, expected_generation, actor, request_id)
            })
        })
    }

    #[pyo3(signature = (candidate_hex, expected_generation=None, actor=None, request_id=None))]
    fn accept_mesh_candidate_json(
        &self,
        py: Python<'_>,
        candidate_hex: &str,
        expected_generation: Option<i64>,
        actor: Option<&str>,
        request_id: Option<&str>,
    ) -> PyResult<String> {
        py.allow_threads(|| {
            self.call_json(|r| {
                r.accept_mesh_candidate(candidate_hex, expected_generation, actor, request_id)
            })
        })
    }

    #[pyo3(signature = (candidate_hex, expected_generation=None, actor=None, request_id=None))]
    fn accept_auto_mesh_merge_json(
        &self,
        py: Python<'_>,
        candidate_hex: &str,
        expected_generation: Option<i64>,
        actor: Option<&str>,
        request_id: Option<&str>,
    ) -> PyResult<String> {
        py.allow_threads(|| {
            self.call_json(|r| {
                r.accept_auto_mesh_merge(candidate_hex, expected_generation, actor, request_id)
            })
        })
    }

    #[pyo3(signature = (group_key, from_dir=None, expected_generation=None, actor=None))]
    fn adopt_mesh_result_json(
        &self,
        py: Python<'_>,
        group_key: &str,
        from_dir: Option<&str>,
        expected_generation: Option<i64>,
        actor: Option<&str>,
    ) -> PyResult<String> {
        py.allow_threads(|| {
            self.call_json(|r| {
                r.adopt_mesh_result(
                    group_key,
                    from_dir.map(Path::new),
                    expected_generation,
                    actor,
                )
            })
        })
    }

    fn export_mesh_inputs_json(
        &self,
        py: Python<'_>,
        group_key: &str,
        dest_dir: &str,
    ) -> PyResult<String> {
        py.allow_threads(|| {
            self.call_json(|r| r.export_mesh_inputs(group_key, Path::new(dest_dir)))
        })
    }

    fn revalidate_mesh_candidate_json(&self, py: Python<'_>, group_key: &str) -> PyResult<String> {
        py.allow_threads(|| self.call_json(|r| r.revalidate_mesh_candidate(group_key)))
    }
}
