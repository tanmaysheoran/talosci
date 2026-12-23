use std::fs;
use std::path::Path;

use crate::cas::Hash;
use crate::polymesh::revision::{
    discover_group_dir, GenerationEvidence, MeshGroupKey, MeshMember, MeshMemberRole, MeshOrigin,
    MeshRevision,
};
use crate::polymesh::view::writer::{
    format_neighbour_labels, write_boundary_fresh, write_faces_fresh, write_labels_fresh,
    write_points_fresh, write_points_with_framing, MeshHeaderCounts,
};
use crate::polymesh::view::{NeighbourPadding, SemanticMeshView};

fn write_tet_fixture(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    let pts: [[f64; 3]; 4] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    let triples: Vec<[u8; 24]> = pts
        .iter()
        .map(|p| {
            let mut out = [0u8; 24];
            out[0..8].copy_from_slice(&p[0].to_le_bytes());
            out[8..16].copy_from_slice(&p[1].to_le_bytes());
            out[16..24].copy_from_slice(&p[2].to_le_bytes());
            out
        })
        .collect();
    write_points_fresh("constant/polyMesh", &triples, &dir.join("points")).unwrap();
    write_faces_fresh(
        "constant/polyMesh",
        &[0, 3, 6, 9, 12],
        &[1, 2, 3, 0, 3, 2, 0, 1, 3, 0, 2, 1],
        &dir.join("faces"),
    )
    .unwrap();
    let counts = MeshHeaderCounts {
        n_points: 4,
        n_cells: 1,
        n_faces: 4,
        n_internal: 0,
    };
    write_labels_fresh(
        "constant/polyMesh",
        "owner",
        counts,
        &[0, 0, 0, 0],
        &dir.join("owner"),
    )
    .unwrap();
    let nei = format_neighbour_labels(&[], 4, NeighbourPadding::InternalOnly);
    write_labels_fresh(
        "constant/polyMesh",
        "neighbour",
        counts,
        &nei,
        &dir.join("neighbour"),
    )
    .unwrap();
    write_boundary_fresh(
        "constant/polyMesh",
        &[("wall".into(), "wall".into(), 0, 4, vec![])],
        &dir.join("boundary"),
    )
    .unwrap();
}

#[test]
fn semantic_view_roundtrips_framing_and_validates_strict_headers() {
    let dir = tempfile::tempdir().unwrap();
    write_tet_fixture(dir.path());
    let view = SemanticMeshView::open(dir.path()).unwrap();
    assert_eq!(view.points.count(), 4);
    assert_eq!(view.faces.face_count(), 4);
    assert_eq!(view.incidence.cell_count(), 1);
    assert_eq!(view.incidence.internal_faces(), 0);
    assert!(!view.boundary.has_coupled_or_unknown_patches());
    assert!(view.capabilities(false).write_point_motion.is_available());

    let adj = view.incidence.build_cell_faces();
    assert_eq!(adj.cell_faces(0), &[0, 1, 2, 3]);

    let (prefix, suffix) = view.points.framing();
    let rewritten = dir.path().join("points.rewritten");
    let triples: Vec<_> = (0..view.points.count())
        .map(|i| view.points.raw_triple(i))
        .collect();
    write_points_with_framing(prefix, suffix, triples, &rewritten).unwrap();
    assert_eq!(
        fs::read(dir.path().join("points")).unwrap(),
        fs::read(&rewritten).unwrap()
    );

    let missing_arch = fs::read(dir.path().join("points")).unwrap();
    let text = String::from_utf8_lossy(&missing_arch[..view.points.payload.start])
        .replace("arch        \"LSB;label=32;scalar=64\";", "");
    let mut bad_points = text.into_bytes();
    bad_points.extend_from_slice(&missing_arch[view.points.payload.start..]);
    fs::write(dir.path().join("points"), bad_points).unwrap();
    assert!(SemanticMeshView::open(dir.path()).is_err());
}

#[test]
fn group_key_and_revision_digest_are_canonical() {
    assert_eq!(
        discover_group_dir("case/constant/polyMesh/points"),
        Some(("case/constant/polyMesh".into(), "points".into()))
    );
    assert_eq!(
        discover_group_dir("case/constant/polyMeshBackup/points"),
        None
    );

    let key = MeshGroupKey::from_dir("aero/processor3/0.5/fluid/polyMesh").unwrap();
    assert_eq!(key.case_root, "aero");
    assert_eq!(key.partition, Some(3));
    assert_eq!(key.instance, "0.5");
    assert_eq!(key.region.as_deref(), Some("fluid"));

    let m1 = MeshMember {
        relative_path: "case/constant/polyMesh/points".into(),
        member_path: "points".into(),
        artifact_id: Hash::of_bytes(b"art1"),
        content_hash: Hash::of_bytes(b"pts"),
        size: 3,
        mode: "0644".into(),
        role: MeshMemberRole::Points,
    };
    let m2 = MeshMember {
        relative_path: "case/constant/polyMesh/faces".into(),
        member_path: "faces".into(),
        artifact_id: Hash::of_bytes(b"art2"),
        content_hash: Hash::of_bytes(b"fcs"),
        size: 3,
        mode: "0644".into(),
        role: MeshMemberRole::Faces,
    };
    let key = MeshGroupKey::from_dir("case/constant/polyMesh").unwrap();
    let rev_a = MeshRevision::from_members(
        key.clone(),
        vec![m1.clone(), m2.clone()],
        GenerationEvidence {
            origin: MeshOrigin::Direct,
            ..Default::default()
        },
    )
    .unwrap();
    let rev_b =
        MeshRevision::from_members(key, vec![m2, m1], GenerationEvidence::default()).unwrap();
    assert_eq!(rev_a.revision_digest, rev_b.revision_digest);
}
