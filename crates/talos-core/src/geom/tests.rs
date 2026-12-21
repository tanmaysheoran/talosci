use super::*;
use crate::cas::InMemoryChunkStore;
use crate::mesh::{encode_file, generate_parametric_wing_stl, MeshCodecConfig};
use crate::objects::ArtifactKind;

#[test]
fn cell_bvh_hausdorff_detects_exact_flap_deflection_deviation() {
    let raw_a = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 120, 32, true);
    let raw_b = generate_parametric_wing_stl(1200.0, 350.0, 18.0, 120, 32, true);

    let store = InMemoryChunkStore::new();
    let cfg = MeshCodecConfig::default();
    let oa = encode_file("wing.stl", ArtifactKind::CadStl, &raw_a, &cfg, &store).unwrap();
    let ob = encode_file("wing.stl", ArtifactKind::CadStl, &raw_b, &cfg, &store).unwrap();

    let gdiff = diff_stl_layouts(
        &oa.layout,
        &ob.layout,
        oa.semantic_meta.as_ref(),
        ob.semantic_meta.as_ref(),
        &store,
        true,
    )
    .unwrap();

    assert!(!gdiff.geometry_identical);
    assert!(gdiff.watertight_a && gdiff.watertight_b && !gdiff.watertight_regression);
    assert!(
        gdiff.max_dev_mm > 5.0 && gdiff.max_dev_mm < 25.0,
        "unexpected flap deflection max_dev_mm={}",
        gdiff.max_dev_mm
    );
    assert!(gdiff.p95_dev_mm > 0.0 && gdiff.p95_dev_mm <= gdiff.max_dev_mm);
    assert!(!gdiff.heatmap_samples.is_empty());
}
