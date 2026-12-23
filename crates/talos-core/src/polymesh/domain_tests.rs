//! Analytic fixture tests (F1-F8, G06, G21) exercising correspondence, regions, validation, and composition.

use std::collections::BTreeMap;
use std::path::Path;

use crate::cas::Hash;
use crate::polymesh::changes::diff_points;
use crate::polymesh::compose::interface::extract_local_cavity;
use crate::polymesh::compose::points::compose_points_dir;
use crate::polymesh::compose::topology::compose_local_cavities;
use crate::polymesh::correspondence::{prove_stable_labels, IdentityProofKind};
use crate::polymesh::permutation::prove_permutation;
use crate::polymesh::regions::{analyze_regions, RegionChoice, RegionSeverity};
use crate::polymesh::validation::quality::parse_checkmesh_strict;
use crate::polymesh::validation::{validate_mesh, CheckStatus};
use crate::polymesh::view::writer::{
    format_neighbour_labels, write_boundary_fresh, write_faces_fresh, write_labels_fresh,
    write_points_fresh, MeshHeaderCounts,
};
use crate::polymesh::view::{NeighbourPadding, SemanticMeshView};

fn encode_pt(p: [f64; 3]) -> [u8; 24] {
    let mut out = [0u8; 24];
    out[0..8].copy_from_slice(&p[0].to_le_bytes());
    out[8..16].copy_from_slice(&p[1].to_le_bytes());
    out[16..24].copy_from_slice(&p[2].to_le_bytes());
    out
}

fn write_tets_mesh(dir: &Path, points: &[[f64; 3]], tets: &[[u32; 4]]) {
    std::fs::create_dir_all(dir).unwrap();
    let triples: Vec<[u8; 24]> = points.iter().copied().map(encode_pt).collect();
    let mut face_map: BTreeMap<[u32; 3], Vec<(u32, [u32; 3])>> = BTreeMap::new();
    for (cid, &tet) in tets.iter().enumerate() {
        let p0 = points[tet[0] as usize];
        let p1 = points[tet[1] as usize];
        let p2 = points[tet[2] as usize];
        let p3 = points[tet[3] as usize];
        let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let cross = |a: [f64; 3], b: [f64; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let det = dot(sub(p1, p0), cross(sub(p2, p0), sub(p3, p0)));
        let t = if det >= 0.0 {
            tet
        } else {
            [tet[0], tet[2], tet[1], tet[3]]
        };
        let local_faces = [
            [t[1], t[2], t[3]],
            [t[0], t[3], t[2]],
            [t[0], t[1], t[3]],
            [t[0], t[2], t[1]],
        ];
        for f in local_faces {
            let mut key = f;
            key.sort_unstable();
            face_map.entry(key).or_default().push((cid as u32, f));
        }
    }
    let mut internal = Vec::new();
    let mut boundary = Vec::new();
    for (_, uses) in face_map {
        if uses.len() == 2 {
            let (c0, f0) = uses[0];
            let (c1, f1) = uses[1];
            if c0 < c1 {
                internal.push((c0, c1, f0));
            } else {
                internal.push((c1, c0, f1));
            }
        } else {
            boundary.push((uses[0].0, uses[0].1));
        }
    }
    internal.sort_by_key(|&(o, n, _)| (o, n));
    let n_internal = internal.len();
    let mut offsets = vec![0u32];
    let mut labels = Vec::new();
    let mut owners = Vec::new();
    let mut neighbours = Vec::new();
    for (o, n, f) in internal {
        labels.extend(f);
        offsets.push(labels.len() as u32);
        owners.push(o);
        neighbours.push(n);
    }
    for (o, f) in &boundary {
        labels.extend(*f);
        offsets.push(labels.len() as u32);
        owners.push(*o);
    }
    write_points_fresh("constant/polyMesh", &triples, &dir.join("points")).unwrap();
    write_faces_fresh("constant/polyMesh", &offsets, &labels, &dir.join("faces")).unwrap();
    let counts = MeshHeaderCounts {
        n_points: points.len(),
        n_cells: tets.len(),
        n_faces: owners.len(),
        n_internal,
    };
    write_labels_fresh(
        "constant/polyMesh",
        "owner",
        counts,
        &owners,
        &dir.join("owner"),
    )
    .unwrap();
    let nei = format_neighbour_labels(&neighbours, owners.len(), NeighbourPadding::InternalOnly);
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
        &[(
            "wall".into(),
            "wall".into(),
            n_internal,
            boundary.len(),
            vec![],
        )],
        &dir.join("boundary"),
    )
    .unwrap();
}

fn build_cube_grid_tets(
    nx: usize,
    ny: usize,
    nz: usize,
    offset: [f64; 3],
) -> (Vec<[f64; 3]>, Vec<[u32; 4]>) {
    let idx = |x: usize, y: usize, z: usize| -> u32 {
        (x + y * (nx + 1) + z * (nx + 1) * (ny + 1)) as u32
    };
    let mut points = Vec::new();
    for z in 0..=nz {
        for y in 0..=ny {
            for x in 0..=nx {
                points.push([
                    offset[0] + x as f64,
                    offset[1] + y as f64,
                    offset[2] + z as f64,
                ]);
            }
        }
    }
    let perms = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let mut tets = Vec::new();
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                for perm in perms {
                    let mut c = [x, y, z];
                    let v0 = idx(c[0], c[1], c[2]);
                    c[perm[0]] += 1;
                    let v1 = idx(c[0], c[1], c[2]);
                    c[perm[1]] += 1;
                    let v2 = idx(c[0], c[1], c[2]);
                    c[perm[2]] += 1;
                    let v3 = idx(c[0], c[1], c[2]);
                    tets.push([v0, v1, v2, v3]);
                }
            }
        }
    }
    (points, tets)
}

#[test]
fn f1_f2_f3_f4_direct_merge_validation_and_regional_resolution() {
    let tmp = tempfile::tempdir().unwrap();
    let (base_pts, tets) = build_cube_grid_tets(12, 1, 1, [0.0, 0.0, 0.0]);
    let mut ours_pts = base_pts.clone();
    let mut theirs_pts = base_pts.clone();
    ours_pts[0][0] -= 1.0 / 64.0;
    theirs_pts[12][0] += 1.0 / 64.0;
    let mid = 6usize;
    let agreed = 3usize;
    ours_pts[agreed][2] -= 1.0 / 64.0;
    theirs_pts[agreed][2] -= 1.0 / 64.0;
    ours_pts[mid][1] -= 1.0 / 64.0;
    theirs_pts[mid][1] += 1.0 / 64.0;

    let b_dir = tmp.path().join("f4-b");
    let o_dir = tmp.path().join("f4-o");
    let t_dir = tmp.path().join("f4-t");
    write_tets_mesh(&b_dir, &base_pts, &tets);
    write_tets_mesh(&o_dir, &ours_pts, &tets);
    write_tets_mesh(&t_dir, &theirs_pts, &tets);

    let vb = SemanticMeshView::open(&b_dir).unwrap();
    let vo = SemanticMeshView::open(&o_dir).unwrap();
    let vt = SemanticMeshView::open(&t_dir).unwrap();
    let co = prove_stable_labels(&vb, &vo);
    let ct = prove_stable_labels(&vb, &vt);
    assert_eq!(co.kind, IdentityProofKind::StableLabels);
    assert_eq!(ct.kind, IdentityProofKind::StableLabels);

    let changes = diff_points(&vb, &vo, &vt, &co, &ct).unwrap();
    assert_eq!(changes.counts.ours_only, 1);
    assert_eq!(changes.counts.theirs_only, 1);
    assert_eq!(changes.counts.identical, 1);
    assert_eq!(changes.counts.divergent, 1);
    let analysis = analyze_regions(&Hash::of_bytes(b"f4"), &vb, &changes, &[]);
    assert!(analysis.has_conflicts);
    let conflict = analysis
        .regions
        .iter()
        .find(|r| r.severity == RegionSeverity::Conflict)
        .unwrap();
    assert_eq!(conflict.divergent_points, vec![mid as u32]);

    let out_dir = tmp.path().join("f4-out");
    let choices = BTreeMap::from([(conflict.region_id.clone(), RegionChoice::Theirs)]);
    compose_points_dir(
        &b_dir,
        &o_dir,
        &t_dir,
        &vb,
        &vo,
        &vt,
        &changes,
        &analysis.regions,
        &choices,
        None,
        &out_dir,
    )
    .unwrap();
    let vout = SemanticMeshView::open(&out_dir).unwrap();
    assert_eq!(vout.points.raw_triple(0), vo.points.raw_triple(0));
    assert_eq!(vout.points.raw_triple(12), vt.points.raw_triple(12));
    assert_eq!(vout.points.raw_triple(agreed), vo.points.raw_triple(agreed));
    assert_eq!(vout.points.raw_triple(mid), vt.points.raw_triple(mid));
    let report = validate_mesh(&vout, None, None);
    assert_eq!(report.mandatory_status, CheckStatus::Pass);

    let tet_b = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    let tet_cells = vec![[0, 1, 2, 3]];
    let tet_b_dir = tmp.path().join("tet-b");
    write_tets_mesh(&tet_b_dir, &tet_b, &tet_cells);

    let copy_with_pts = |dst: &Path, pts: &[[f64; 3]]| {
        std::fs::create_dir_all(dst).unwrap();
        for name in ["faces", "owner", "neighbour", "boundary"] {
            std::fs::copy(tet_b_dir.join(name), dst.join(name)).unwrap();
        }
        let triples: Vec<[u8; 24]> = pts.iter().copied().map(encode_pt).collect();
        write_points_fresh("constant/polyMesh", &triples, &dst.join("points")).unwrap();
    };

    let mut f2_o = tet_b.clone();
    let mut f2_t = tet_b.clone();
    f2_o[3][2] = 0.9;
    f2_t[0][2] = 0.1;
    let f2_o_dir = tmp.path().join("f2-o");
    let f2_t_dir = tmp.path().join("f2-t");
    let f2_out = tmp.path().join("f2-res");
    copy_with_pts(&f2_o_dir, &f2_o);
    copy_with_pts(&f2_t_dir, &f2_t);
    let vb2 = SemanticMeshView::open(&tet_b_dir).unwrap();
    let vo2 = SemanticMeshView::open(&f2_o_dir).unwrap();
    let vt2 = SemanticMeshView::open(&f2_t_dir).unwrap();
    let co2 = prove_stable_labels(&vb2, &vo2);
    let ct2 = prove_stable_labels(&vb2, &vt2);
    let ch2 = diff_points(&vb2, &vo2, &vt2, &co2, &ct2).unwrap();
    let reg2 = analyze_regions(&Hash::of_bytes(b"f2"), &vb2, &ch2, &[]);
    assert!(reg2.has_cross_side_interactions);
    compose_points_dir(
        &tet_b_dir,
        &f2_o_dir,
        &f2_t_dir,
        &vb2,
        &vo2,
        &vt2,
        &ch2,
        &reg2.regions,
        &BTreeMap::new(),
        None,
        &f2_out,
    )
    .unwrap();
    let vf2 = SemanticMeshView::open(&f2_out).unwrap();
    let rep_f2 = validate_mesh(&vf2, None, None);
    assert_eq!(rep_f2.mandatory_status, CheckStatus::Pass);
    assert!((rep_f2.quality.unwrap().min_signed_volume - (0.8 / 6.0)).abs() < 1e-12);

    let mut f3_o = tet_b.clone();
    let mut f3_t = tet_b.clone();
    f3_o[3][2] = 0.4;
    f3_t[0][2] = 0.6;
    let f3_o_dir = tmp.path().join("f3-o");
    let f3_t_dir = tmp.path().join("f3-t");
    let f3_out = tmp.path().join("f3-res");
    copy_with_pts(&f3_o_dir, &f3_o);
    copy_with_pts(&f3_t_dir, &f3_t);
    let vo3 = SemanticMeshView::open(&f3_o_dir).unwrap();
    let vt3 = SemanticMeshView::open(&f3_t_dir).unwrap();
    let co3 = prove_stable_labels(&vb2, &vo3);
    let ct3 = prove_stable_labels(&vb2, &vt3);
    let ch3 = diff_points(&vb2, &vo3, &vt3, &co3, &ct3).unwrap();
    let reg3 = analyze_regions(&Hash::of_bytes(b"f3"), &vb2, &ch3, &[]);
    compose_points_dir(
        &tet_b_dir,
        &f3_o_dir,
        &f3_t_dir,
        &vb2,
        &vo3,
        &vt3,
        &ch3,
        &reg3.regions,
        &BTreeMap::new(),
        None,
        &f3_out,
    )
    .unwrap();
    let vf3 = SemanticMeshView::open(&f3_out).unwrap();
    let rep_f3 = validate_mesh(&vf3, None, None);
    assert_eq!(rep_f3.mandatory_status, CheckStatus::Fail);
    assert!(rep_f3
        .witnesses
        .iter()
        .any(|w| w.reason_code == "inverted_cell"));
    assert!((rep_f3.quality.unwrap().min_signed_volume - (-0.2 / 6.0)).abs() < 1e-12);
}

#[test]
fn f5_collision_g06_containment_and_g21_large_translation() {
    let tmp = tempfile::tempdir().unwrap();
    let pts = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.2, 0.2, 0.2],
        [1.2, 0.2, 0.2],
        [0.2, 1.2, 0.2],
        [0.2, 0.2, 1.2],
    ];
    let tets = vec![[0, 1, 2, 3], [4, 5, 6, 7]];
    write_tets_mesh(&tmp.path().join("f5"), &pts, &tets);
    let vf5 = SemanticMeshView::open(&tmp.path().join("f5")).unwrap();
    let rep = validate_mesh(&vf5, None, None);
    assert_eq!(rep.mandatory_status, CheckStatus::Fail);
    assert_eq!(rep.intersection_pairs, vec![(0, 1)]);

    let nested = vec![
        [0.0, 0.0, 0.0],
        [4.0, 0.0, 0.0],
        [0.0, 4.0, 0.0],
        [0.0, 0.0, 4.0],
        [0.2, 0.2, 0.2],
        [0.5, 0.2, 0.2],
        [0.2, 0.5, 0.2],
        [0.2, 0.2, 0.5],
    ];
    write_tets_mesh(&tmp.path().join("g06"), &nested, &tets);
    let vg06 = SemanticMeshView::open(&tmp.path().join("g06")).unwrap();
    let rep_g06 = validate_mesh(&vg06, None, None);
    assert_eq!(rep_g06.mandatory_status, CheckStatus::Fail);
    assert_eq!(rep_g06.intersection_pairs, vec![(0, 1)]);

    let (shifted, strip) = build_cube_grid_tets(3, 1, 1, [1.0e7, -2.0e7, 5.0e6]);
    write_tets_mesh(&tmp.path().join("g21"), &shifted, &strip);
    let vg21 = SemanticMeshView::open(&tmp.path().join("g21")).unwrap();
    assert_eq!(
        validate_mesh(&vg21, None, None).mandatory_status,
        CheckStatus::Pass
    );
}

#[test]
fn f7_verified_permutation_and_f8_local_cavity_replacements() {
    let tmp = tempfile::tempdir().unwrap();
    let (base_pts, base_tets) = build_cube_grid_tets(5, 3, 3, [0.0, 0.0, 0.0]);
    let b_dir = tmp.path().join("f8-b");
    write_tets_mesh(&b_dir, &base_pts, &base_tets);

    let n = base_pts.len();
    let perm: Vec<u32> = (0..n as u32).rev().collect();
    let mut perm_pts = vec![[0.0; 3]; n];
    for (old, &new) in perm.iter().enumerate() {
        perm_pts[new as usize] = base_pts[old];
    }
    let perm_tets: Vec<[u32; 4]> = base_tets
        .iter()
        .rev()
        .map(|t| {
            [
                perm[t[0] as usize],
                perm[t[1] as usize],
                perm[t[2] as usize],
                perm[t[3] as usize],
            ]
        })
        .collect();
    let p_dir = tmp.path().join("f7-perm");
    write_tets_mesh(&p_dir, &perm_pts, &perm_tets);
    let vb = SemanticMeshView::open(&b_dir).unwrap();
    let vp = SemanticMeshView::open(&p_dir).unwrap();
    let proof = prove_permutation(&vb, &vp, None);
    assert_eq!(proof.kind, IdentityProofKind::VerifiedPermutation);
    assert_eq!(proof.point_base_to_side.as_deref(), Some(perm.as_slice()));

    let subdivide_tet = |pts: &[[f64; 3]], tets: &[[u32; 4]], target_cell: usize| {
        let mut new_pts = pts.to_vec();
        let tet = tets[target_cell];
        let centroid = [
            (pts[tet[0] as usize][0]
                + pts[tet[1] as usize][0]
                + pts[tet[2] as usize][0]
                + pts[tet[3] as usize][0])
                * 0.25,
            (pts[tet[0] as usize][1]
                + pts[tet[1] as usize][1]
                + pts[tet[2] as usize][1]
                + pts[tet[3] as usize][1])
                * 0.25,
            (pts[tet[0] as usize][2]
                + pts[tet[1] as usize][2]
                + pts[tet[2] as usize][2]
                + pts[tet[3] as usize][2])
                * 0.25,
        ];
        let c_idx = new_pts.len() as u32;
        new_pts.push(centroid);
        let mut new_tets = Vec::with_capacity(tets.len() + 3);
        for (i, &t) in tets.iter().enumerate() {
            if i == target_cell {
                new_tets.push([c_idx, t[1], t[2], t[3]]);
                new_tets.push([t[0], c_idx, t[2], t[3]]);
                new_tets.push([t[0], t[1], c_idx, t[3]]);
                new_tets.push([t[0], t[1], t[2], c_idx]);
            } else {
                new_tets.push(t);
            }
        }
        (new_pts, new_tets)
    };

    let cube_cell = |cx: usize, cy: usize, cz: usize| -> usize { (cx + cy * 5 + cz * 15) * 6 };
    let cell_left = cube_cell(1, 1, 1);
    let cell_right = cube_cell(3, 1, 1);
    let (o_pts, o_tets) = subdivide_tet(&base_pts, &base_tets, cell_left);
    let (t_pts, t_tets) = subdivide_tet(&base_pts, &base_tets, cell_right);
    let o_dir = tmp.path().join("f8-o");
    let t_dir = tmp.path().join("f8-t");
    write_tets_mesh(&o_dir, &o_pts, &o_tets);
    write_tets_mesh(&t_dir, &t_pts, &t_tets);

    let vo = SemanticMeshView::open(&o_dir).unwrap();
    let vt = SemanticMeshView::open(&t_dir).unwrap();
    let cav_o = extract_local_cavity(&vb, &vo).unwrap();
    let cav_t = extract_local_cavity(&vb, &vt).unwrap();

    let combined_dir = tmp.path().join("f8-combined");
    let summary = compose_local_cavities(
        &vb,
        &vo,
        &vt,
        &cav_o,
        &cav_t,
        &BTreeMap::new(),
        &combined_dir,
    )
    .unwrap();
    assert_eq!(summary.point_count, base_pts.len() + 2);
    assert_eq!(summary.cell_count, base_tets.len() + 6);
    assert_eq!(
        summary.internal_face_count,
        vb.incidence.internal_faces() + 12
    );
    let vc = SemanticMeshView::open(&combined_dir).unwrap();
    assert_eq!(
        validate_mesh(&vc, None, None).mandatory_status,
        CheckStatus::Pass
    );

    let overlap_dir = tmp.path().join("f8-overlap");
    assert!(compose_local_cavities(
        &vb,
        &vo,
        &vo,
        &cav_o,
        &cav_o,
        &BTreeMap::new(),
        &overlap_dir,
    )
    .is_err());

    let strict_missing = parse_checkmesh_strict("Checking geometry...\nMesh OK.\n", 0);
    assert_eq!(strict_missing.status, CheckStatus::Inconclusive);
    let strict_ok = parse_checkmesh_strict(
        "Mesh non-orthogonality Max: 24.5 average: 6.1\nMax skewness = 0.42 OK.\nMesh OK.\n",
        0,
    );
    assert_eq!(strict_ok.status, CheckStatus::Pass);
}
