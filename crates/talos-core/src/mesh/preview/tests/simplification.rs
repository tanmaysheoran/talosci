use super::*;
use crate::mesh::generate_parametric_wing_stl;
use crate::mesh::preview::simplify::simplify;
use crate::mesh::preview::surface::{bounds, Surface};

fn sorted(mut tris: Vec<Tri>) -> Vec<[[u32; 3]; 3]> {
    let mut keys: Vec<_> = tris
        .iter_mut()
        .map(|tri| {
            let first = (0..3).min_by(|&a, &b| tri[a].partial_cmp(&tri[b]).unwrap());
            tri.rotate_left(first.unwrap());
            tri.map(|p| p.map(|x| (x + 0.0).to_bits()))
        })
        .collect();
    keys.sort_unstable();
    keys
}

#[test]
fn meshes_within_budget_keep_every_source_face_and_coordinate() {
    let tris = sphere([0.1, -3.7, 12.3], 1.7, 12);
    for mesh in all_stl_paths(&stl(&tris), tris.len() as u32) {
        assert_consistent(&mesh);
        assert!(!mesh.decimated);
        assert!(mesh.vertex_colors.is_none());
        assert_eq!(sorted(triangles(&mesh)), sorted(tris.clone()));
        assert_eq!(mesh.vertex_count as usize, tris.len() / 2 + 2);
    }
}

#[test]
fn thin_closed_sheets_stay_closed_and_apart() {
    let n = 80;
    let thickness = 0.002f32;
    let height = |i: usize, j: usize, side: usize| {
        let (x, y) = (i as f32 / n as f32, j as f32 / n as f32);
        [x, y, 0.1 * (3.0 * x).sin() * y + thickness * side as f32]
    };
    let mut tris = grid(n, n, |_, _| true, |i, j| height(i, j, 1));
    tris.extend(grid(n, n, |_, _| true, |i, j| height(j, i, 0)));
    tris.extend(grid(n, 1, |_, _| true, |i, s| height(i, 0, s)));
    tris.extend(grid(n, 1, |_, _| true, |i, s| height(n - i, n, s)));
    tris.extend(grid(n, 1, |_, _| true, |j, s| height(n, j, s)));
    tris.extend(grid(n, 1, |_, _| true, |j, s| height(0, n - j, s)));
    let source = topology(&tris);
    assert_eq!((source.euler, source.boundary_loops), (2, 0));
    for mesh in all_stl_paths(&stl(&tris), 1_500) {
        assert_consistent(&mesh);
        assert!(mesh.decimated);
        assert!(mesh.preview_triangle_count <= 1_500);
        let reduced = triangles(&mesh);
        assert_eq!(topology(&reduced), source);
        let ratio = volume(&reduced) / volume(&tris);
        assert!((0.9..1.1).contains(&ratio), "volume ratio {ratio}");
    }
}

#[test]
fn genuine_openings_survive_reduction() {
    let hole =
        |i: usize, j: usize| [(10, 10), (30, 12), (20, 32)].contains(&(i / 2 * 2, j / 2 * 2));
    let plate = grid(40, 40, |i, j| !hole(i, j), |i, j| [i as f32, j as f32, 0.0]);
    let tube = grid(
        48,
        30,
        |_, _| true,
        |i, j| {
            let angle = turn(i % 48, 48);
            [angle.cos(), angle.sin(), j as f32 * 0.1]
        },
    );
    for (tris, loops, target) in [(plate, 4, 12), (tube, 2, 200)] {
        let source = topology(&tris);
        assert_eq!(source.boundary_loops, loops);
        let mesh = preview_binary_stl(&stl(&tris), target).unwrap();
        assert_consistent(&mesh);
        assert!(mesh.preview_triangle_count < 201);
        assert_eq!(topology(&triangles(&mesh)), source);
    }
}

#[test]
fn separate_shells_are_never_joined_or_dropped() {
    let mut tris = sphere([0.0; 3], 10.0, 40);
    for i in 0..25 {
        tris.extend(sphere([12.0 + 0.021 * i as f32, 0.0, 0.0], 0.01, 6));
    }
    let source = topology(&tris);
    assert_eq!(source.components, 26);
    let mesh = preview_binary_stl(&stl(&tris), 300).unwrap();
    assert_consistent(&mesh);
    assert!(mesh.preview_triangle_count <= 300);
    assert_eq!(topology(&triangles(&mesh)), source);

    let floor = preview_binary_stl(&stl(&tris), 12).unwrap();
    assert!(floor.preview_triangle_count >= 26 * 4);
    assert_eq!(topology(&triangles(&floor)), source);
}

#[test]
fn flat_faces_reduce_to_their_sharp_corners() {
    let tris = cuboid([-2.0, 1.0, 5.0], [4.0, 0.5, 9.0], 20);
    for mesh in all_stl_paths(&stl(&tris), 12) {
        assert_eq!(mesh.preview_triangle_count, 12);
        assert_eq!(mesh.vertex_count, 8);
        assert_eq!(mesh.bbox_min, [-2.0, 1.0, 5.0]);
        assert_eq!(mesh.bbox_max, [2.0, 1.5, 14.0]);
        assert!((volume(&triangles(&mesh)) - 18.0).abs() < 1e-4);
    }
}

#[test]
fn curved_surfaces_stay_close_to_the_source() {
    let tris = sphere([0.0; 3], 1.0, 100);
    let mesh = preview_binary_stl(&stl(&tris), 2_000).unwrap();
    assert!((1_900..=2_000).contains(&mesh.preview_triangle_count));
    let worst = triangles(&mesh)
        .iter()
        .map(|[a, b, c]| {
            let center = [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0);
            1.0 - center.iter().map(|x| x * x).sum::<f32>().sqrt()
        })
        .fold(0.0, f32::max);
    assert!(worst < 0.02, "sagitta {worst}");
}

#[test]
fn watertight_wings_use_most_of_a_small_budget() {
    for span_segments in [12, 40, 60] {
        let bytes = generate_parametric_wing_stl(1200.0, 350.0, 12.0, span_segments, 8, true);
        let source = topology(&triangles(&preview_binary_stl(&bytes, 100_000).unwrap()));
        assert_eq!(source.boundary_loops, 0);
        for mesh in all_stl_paths(&bytes, 150) {
            assert_consistent(&mesh);
            assert!((140..=150).contains(&mesh.preview_triangle_count));
            assert_eq!(topology(&triangles(&mesh)), source);
        }
    }
}

#[test]
fn shared_edges_between_solids_are_kept() {
    let mut tris = cuboid([0.0; 3], [1.0; 3], 8);
    tris.extend(cuboid([1.0, 1.0, 0.0], [1.0; 3], 8));
    let source = topology(&tris);
    assert_eq!(source.irregular_edges, 8);
    let mesh = preview_binary_stl(&stl(&tris), 100).unwrap();
    let reduced = topology(&triangles(&mesh));
    assert!(mesh.preview_triangle_count < tris.len() as u32 / 4);
    assert_eq!(reduced, source);
}

#[test]
fn ugrid_boundaries_reduce_without_leaks() {
    let tris = sphere([0.0; 3], 3.0, 40);
    let points = 3 * tris.len() as u32;
    let mut bytes = Vec::new();
    for count in [points, tris.len() as u32, 0, 0, 0, 0, 0] {
        bytes.extend(count.to_be_bytes());
    }
    for x in tris.iter().flatten().flatten() {
        bytes.extend(f64::from(*x).to_be_bytes());
    }
    bytes.extend((1..=points).flat_map(u32::to_be_bytes));
    bytes.extend(tris.iter().flat_map(|_| 1u32.to_be_bytes()));
    let mesh = preview_as("ball.b8.ugrid", &bytes, "ugrid-v1", 500);
    assert_consistent(&mesh);
    assert!(mesh.preview_triangle_count <= 500);
    assert_eq!(topology(&triangles(&mesh)), topology(&tris));
}

#[test]
fn unusable_input_is_rejected_or_omitted() {
    let tris = sphere([0.0; 3], 1.0, 4);
    let bytes = stl(&tris);
    assert!(preview_binary_stl(&bytes[..bytes.len() - 1], 100).is_err());
    assert!(preview_binary_stl(b"solid ascii\nendsolid ascii\n", 100).is_err());
    assert!(preview_binary_stl(&stl(&[[[1.0; 3]; 3]; 20]), 12).is_err());

    let mut broken = tris.clone();
    broken[3][1][2] = f32::NAN;
    broken[9][0][0] = f32::INFINITY;
    for mesh in all_stl_paths(&stl(&broken), 1_000) {
        assert_consistent(&mesh);
        assert!(mesh.decimated);
        assert_eq!(mesh.original_triangle_count as usize, tris.len());
        assert_eq!(mesh.preview_triangle_count as usize, tris.len() - 2);
    }

    let empty = preview_binary_stl(&stl(&[]), 100).unwrap();
    assert_consistent(&empty);
    assert_eq!((empty.vertex_count, empty.decimated), (0, false));
}

#[test]
#[ignore = "timing check for optimized builds"]
fn million_triangle_reduction_time() {
    let tris = sphere([0.0; 3], 1.0, 500);
    let bytes = stl(&tris);
    let start = std::time::Instant::now();
    let mesh = preview_binary_stl(&bytes, 40_000).unwrap();
    println!(
        "{} to {} triangles in {:?}",
        tris.len(),
        mesh.preview_triangle_count,
        start.elapsed()
    );
    assert!(mesh.preview_triangle_count <= 40_000);
    assert_eq!(topology(&triangles(&mesh)), topology(&tris));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn prop_reduction_preserves_topology_of_irregular_meshes(
        missing in prop::collection::vec(0usize..100, 0..30),
        glued in prop::collection::vec((0usize..121, 0usize..121), 0..12),
        heights in prop::collection::vec(0.0f32..0.6, 121),
        shades in prop::option::of(prop::collection::vec(0u8..3, 200)),
    ) {
        let mut alias: Vec<usize> = (0..121).collect();
        for (a, b) in glued {
            alias[a] = alias[b];
        }
        let points: Vec<[f32; 3]> = (0..121)
            .map(|v| [(v / 11) as f32, (v % 11) as f32, heights[v]])
            .collect();
        let tris = grid(
            10,
            10,
            |i, j| !missing.contains(&(10 * i + j)),
            |i, j| points[alias[11 * i + j]],
        );
        let flat = tris.as_flattened();
        let faces: Vec<_> = (0..tris.len() as u32).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
        let colors = shades.map(|s| s[..tris.len()].iter().map(|&c| [c; 3]).collect());
        let mut surface = Surface::weld(flat, faces, colors).unwrap();
        surface.drop_redundant_faces();
        let corners = |s: &Surface| -> Vec<Tri> {
            s.faces.iter().map(|f| f.map(|v| s.positions[v as usize])).collect()
        };
        let source = topology(&corners(&surface));
        simplify(&mut surface, 1);
        prop_assert_eq!(topology(&corners(&surface)), source);
        let mesh = surface.into_preview(tris.len() as u32, bounds(flat.iter()));
        assert_consistent(&mesh);
    }
}
