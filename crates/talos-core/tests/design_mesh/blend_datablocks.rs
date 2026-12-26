use crate::blend_datablocks_fixture::{
    Placement, Project, IDENTITY, NODE, PLAIN, POSITIONS, TRIANGLE, UNUSED,
};
use crate::{arr, colors, has_warning, indices, near, positions};
use serde_json::Value;
use std::f32::consts::FRAC_PI_2;
use talos_core::design_mesh::blend;

const OFFSET_TRIANGLE: [f32; 9] = [5., 0., 0., 7., 0., 0., 5., 2., 0.];

fn paired(big: bool, wide: bool) -> Project {
    let mut project = Project::new(big, wide);
    project.object(1, "OBLeft", 10, PLAIN);
    project.object(2, "OBRight", 11, PLAIN);
    project.mesh(10, "MELeftMesh", 20, &TRIANGLE);
    project.mesh(11, "MERightMesh", 21, &OFFSET_TRIANGLE);
    project
}

fn with_materials(mut project: Project) -> Vec<u8> {
    project.material(20, "MARed", [0.1; 3], [1., 0., 0.]);
    project.material(21, "MABlue", [0.2; 3], [0., 0., 1.]);
    project.finish()
}

fn single(extra: impl FnOnce(&mut Project)) -> Result<Value, String> {
    let mut project = Project::new(false, true);
    project.object(1, "OBPart", 10, PLAIN);
    project.mesh(10, "MEPart", 20, &TRIANGLE);
    extra(&mut project);
    project.material(20, "MARed", [0.1; 3], [1., 0., 0.]);
    blend::scene(&project.finish())
}

fn corners(scene: &Value, object: usize) -> Vec<[f64; 3]> {
    let object = &scene["objects"][object];
    let first = object["first_triangle"].as_u64().unwrap() as usize * 3;
    let count = object["triangle_count"].as_u64().unwrap() as usize * 3;
    let points = positions(scene);
    indices(scene)[first..first + count]
        .iter()
        .map(|&vertex| points[vertex])
        .collect()
}

#[test]
fn meshes_and_materials_reusing_nested_addresses_keep_their_own_contents() {
    for (big, wide) in [(false, true), (true, true), (false, false), (true, false)] {
        let scene = blend::scene(&with_materials(paired(big, wide))).unwrap();
        assert_eq!(arr(&scene["objects"]).len(), 2);
        for (object, (name, material, color, expected)) in [
            ("Left", "Red", [1., 0., 0.], TRIANGLE),
            ("Right", "Blue", [0., 0., 1.], OFFSET_TRIANGLE),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(scene["objects"][object]["name"], name);
            assert_eq!(scene["objects"][object]["material"], material);
            let expected: Vec<_> = expected
                .chunks_exact(3)
                .map(|xyz| [xyz[0], xyz[1], xyz[2]].map(f64::from))
                .collect();
            assert_eq!(corners(&scene, object), expected);
            let first = scene["objects"][object]["first_triangle"].as_u64().unwrap() as usize * 3;
            let shown = colors(&scene)[indices(&scene)[first]];
            for (actual, expected) in shown.into_iter().zip(color) {
                near(actual, expected, 1e-6);
            }
        }
    }
}

#[test]
fn an_address_repeated_inside_one_datablock_fails_only_when_it_is_needed() {
    let clean = single(|_| {}).unwrap();
    let unused = single(|project| {
        project.floats(UNUSED, &[1.]);
        project.floats(UNUSED, &[2.]);
    });
    assert_eq!(unused.unwrap(), clean);
    let identical = single(|project| project.floats(POSITIONS, &TRIANGLE));
    assert_eq!(identical.unwrap(), clean);
    let conflicting = single(|project| project.floats(POSITIONS, &OFFSET_TRIANGLE));
    assert!(conflicting.unwrap_err().contains("ambiguous Blender data"));
    let restored = single(|project| {
        project.floats(POSITIONS, &OFFSET_TRIANGLE);
        project.floats(POSITIONS, &TRIANGLE);
    });
    assert!(restored.unwrap_err().contains("ambiguous Blender data"));
}

#[test]
fn a_nested_address_never_resolves_into_another_datablock() {
    let mut project = Project::new(false, true);
    project.object(1, "OBWhole", 10, PLAIN);
    project.object(2, "OBDangling", 11, PLAIN);
    project.mesh(10, "MEWhole", 0, &TRIANGLE);
    project.mesh_header(11, "MEDangling", 2, [3, 1, 3], 1);
    let scene = blend::scene(&project.finish()).unwrap();
    assert_eq!(arr(&scene["objects"]).len(), 1);
    assert_eq!(scene["objects"][0]["name"], "Whole");
    assert!(has_warning(
        &scene,
        "\"Dangling\" was left out: unresolved Blender data address within its datablock."
    ));
}

#[test]
fn a_repeated_datablock_address_fails_only_when_it_is_referenced() {
    let mut unreferenced = paired(false, true);
    unreferenced.mesh(12, "MESpare", 0, &TRIANGLE);
    unreferenced.mesh(12, "MEOther", 0, &OFFSET_TRIANGLE);
    let scene = blend::scene(&with_materials(unreferenced)).unwrap();
    assert_eq!(arr(&scene["objects"]).len(), 2);
    let mut referenced = paired(false, true);
    referenced.mesh(11, "MEOther", 0, &TRIANGLE);
    let scene = blend::scene(&with_materials(referenced)).unwrap();
    assert_eq!(arr(&scene["objects"]).len(), 1);
    assert_eq!(scene["objects"][0]["name"], "Left");
    assert!(has_warning(
        &scene,
        "\"Right\" was left out: ambiguous Blender ME address"
    ));
    let mut objects = paired(false, true);
    objects.object(1, "OBTwin", 11, PLAIN);
    let scene = blend::scene(&with_materials(objects)).unwrap();
    assert_eq!(arr(&scene["objects"]).len(), 1);
    assert_eq!(scene["objects"][0]["name"], "Right");
    for name in ["Left", "Twin"] {
        assert!(has_warning(
            &scene,
            &format!("\"{name}\" was left out: ambiguous Blender OB address")
        ));
    }
}

#[test]
fn an_ambiguous_material_node_shows_the_stored_color_with_a_warning() {
    let mut project = Project::new(false, true);
    project.object(1, "OBPart", 10, PLAIN);
    project.mesh(10, "MEPart", 20, &TRIANGLE);
    project.material(20, "MARed", [0.25; 3], [1., 0., 0.]);
    project.floats(NODE, &[0.]);
    let scene = blend::scene(&project.finish()).unwrap();
    assert_eq!(scene["objects"][0]["material"], "Red");
    assert_eq!(colors(&scene)[0], [0.25; 3]);
    assert!(has_warning(&scene, "material nodes could not be read"));
}

#[test]
fn the_current_material_alpha_takes_precedence_over_the_retired_field() {
    let scene = single(|_| {}).unwrap();
    assert_eq!(scene["objects"][0]["properties"]["diffuse_alpha"], 1.0);
    assert!(!has_warning(&scene, "transparency"));
}

#[test]
fn parented_objects_compose_each_saved_transform_and_parent_inverse() {
    let mut shift = IDENTITY;
    shift[12] = -1.;
    let turned = Placement {
        location: [10., 0., 0.],
        scale: [2.; 3],
        turn: FRAC_PI_2,
        ..PLAIN
    };
    let shifted = Placement {
        parent: 3,
        parent_kind: 4,
        parent_inverse: shift,
        location: [0., 1., 0.],
        ..PLAIN
    };
    for wide in [false, true] {
        let mut project = Project::new(false, wide);
        project.object(
            1,
            "OBChild",
            10,
            Placement {
                parent: 2,
                ..turned
            },
        );
        project.object(2, "OBMiddle", 0, shifted);
        project.object(3, "OBRoot", 0, turned);
        project.mesh(10, "MEPart", 0, &TRIANGLE);
        let scene = blend::scene(&project.finish()).unwrap();
        let expected = [[8., 18., 0.], [4., 18., 0.], [8., 14., 0.]];
        let actual = corners(&scene, 0);
        assert_eq!(actual.len(), expected.len());
        for (actual, expected) in actual.iter().zip(expected) {
            for axis in 0..3 {
                near(actual[axis], expected[axis], 1e-6);
            }
        }
    }
}

#[test]
fn parents_without_a_saved_static_placement_are_rejected() {
    for (parent, parent_kind, reason) in [
        (1, 0, "circular"),
        (2, 7, "bone or vertex"),
        (9, 0, "unresolved or mismatched Blender OB address"),
        (10, 0, "unresolved or mismatched Blender OB address"),
    ] {
        let mut project = Project::new(false, true);
        let placement = Placement {
            parent,
            parent_kind,
            ..PLAIN
        };
        project.object(1, "OBPart", 10, placement);
        project.object(2, "OBRoot", 0, PLAIN);
        project.mesh(10, "MEPart", 0, &TRIANGLE);
        let error = blend::scene(&project.finish()).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn damaged_datablocks_return_without_panicking() {
    let bytes = with_materials(paired(false, true));
    for position in (0..bytes.len()).step_by(5) {
        for value in [0, 1, 0x7f, 0xff] {
            let mut damaged = bytes.clone();
            damaged[position] = value;
            let _ = blend::scene(&damaged);
        }
        let _ = blend::scene(&bytes[..position]);
    }
}
