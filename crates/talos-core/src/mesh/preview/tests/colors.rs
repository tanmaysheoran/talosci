use std::collections::BTreeMap;

use super::*;

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const VISCAM_RED: u16 = 0x8000 | 31 << 10;
const VISCAM_BLUE: u16 = 0x8000 | 31;
const MAGICS_RED: u16 = 31;
const MAGICS_BLUE: u16 = 31 << 10;

fn magics_stl(object: [u8; 3], tris: &[Tri], attr: impl Fn(usize) -> u16) -> Vec<u8> {
    let mut bytes = colored_stl("part COLOR=", tris, attr);
    bytes[11..14].copy_from_slice(&object);
    bytes[14] = 255;
    bytes
}

fn area_by_color(mesh: &PreviewMesh) -> BTreeMap<[u8; 3], f64> {
    use crate::mesh::preview::quadric::{dot, face_normal};

    let colors = mesh.vertex_colors.as_ref().unwrap();
    let color = |v: u32| [0, 1, 2].map(|k| (colors[3 * v as usize + k] * 255.0).round() as u8);
    let mut areas = BTreeMap::new();
    for (face, tri) in mesh.indices.chunks_exact(3).zip(triangles(mesh)) {
        assert_eq!(color(face[0]), color(face[1]));
        assert_eq!(color(face[0]), color(face[2]));
        let normal = face_normal(tri.map(|p| p.map(f64::from)));
        *areas.entry(color(face[0])).or_default() += 0.5 * dot(normal, normal).sqrt();
    }
    areas
}

fn is_left(tri: &Tri) -> bool {
    tri.iter().map(|p| p[0]).sum::<f32>() < 1.5
}

#[test]
fn color_regions_survive_both_conventions_and_every_path() {
    let tris = cuboid([0.0; 3], [1.0; 3], 16);
    let pick = |left, right| {
        let tris = &tris;
        move |i: usize| if is_left(&tris[i]) { left } else { right }
    };
    let viscam = colored_stl("viscam", &tris, pick(VISCAM_RED, VISCAM_BLUE));
    let magics = magics_stl([9, 9, 9], &tris, pick(MAGICS_RED, MAGICS_BLUE));
    let object = magics_stl(RED, &tris, pick(0x8000, MAGICS_BLUE));
    for bytes in [viscam, magics, object] {
        for target in [tris.len() as u32, 60] {
            for mesh in all_stl_paths(&bytes, target) {
                assert_consistent(&mesh);
                assert!(mesh.preview_triangle_count <= target);
                assert_eq!(topology(&triangles(&mesh)), topology(&tris));
                let areas = area_by_color(&mesh);
                assert_eq!(areas.keys().copied().collect::<Vec<_>>(), [BLUE, RED]);
                assert!((areas[&RED] - 3.0).abs() < 1e-4, "{areas:?}");
                assert!((areas[&BLUE] - 3.0).abs() < 1e-4, "{areas:?}");
            }
        }
    }
}

#[test]
fn object_color_applies_when_faces_carry_no_attributes() {
    let tris = sphere([0.0; 3], 1.0, 12);
    for mesh in all_stl_paths(&magics_stl([10, 200, 30], &tris, |_| 0), 100) {
        assert_consistent(&mesh);
        let areas = area_by_color(&mesh);
        assert_eq!(areas.keys().copied().collect::<Vec<_>>(), [[10, 200, 30]]);
        assert_eq!(mesh.vertex_count, mesh.preview_triangle_count / 2 + 2);
    }
}

#[test]
fn ambiguous_attributes_are_not_shown_as_colors() {
    let tris = sphere([0.0; 3], 1.0, 8);
    let cases: [fn(usize) -> u16; 5] = [
        |_| 0,
        |i| i as u16 % 7,
        |i| if i == 0 { 5 } else { VISCAM_RED },
        |_| u16::MAX,
        |i| [0, 0x8000][i % 2],
    ];
    for attr in cases {
        for mesh in all_stl_paths(&colored_stl("unmarked", &tris, attr), 1_000) {
            assert!(mesh.vertex_colors.is_none());
        }
    }
    let mut truncated_marker = colored_stl("", &tris, |_| 7);
    truncated_marker[72..78].copy_from_slice(b"COLOR=");
    let mesh = preview_binary_stl(&truncated_marker, 1_000).unwrap();
    assert!(mesh.vertex_colors.is_none());
}

#[test]
fn colors_never_change_geometry_limits() {
    let tris = sphere([0.0; 3], 1.0, 40);
    let noisy = colored_stl("noisy", &tris, |i| {
        0x8000 | (i as u32).wrapping_mul(2_654_435_761).to_be_bytes()[0] as u16
    });
    let mesh = preview_binary_stl(&noisy, 500).unwrap();
    assert_consistent(&mesh);
    assert!(mesh.preview_triangle_count <= 500);
    assert_eq!(topology(&triangles(&mesh)), topology(&tris));
}

#[test]
fn color_field_is_optional_in_serialized_previews() {
    let tris = sphere([0.0; 3], 1.0, 4);
    let plain = preview_binary_stl(&stl(&tris), 100).unwrap();
    let json = serde_json::to_value(&plain).unwrap();
    assert!(json.get("vertex_colors").is_none());
    let restored: PreviewMesh = serde_json::from_value(json).unwrap();
    assert!(restored.vertex_colors.is_none());

    let colored = preview_binary_stl(&colored_stl("", &tris, |_| VISCAM_BLUE), 100).unwrap();
    let json = serde_json::to_value(&colored).unwrap();
    assert_eq!(
        json["vertex_colors"].as_array().unwrap().len(),
        colored.positions.len()
    );
}
