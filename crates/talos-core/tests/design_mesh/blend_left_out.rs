use crate::blend_datablocks_fixture::{Placement, Project, Slots, PLAIN, TRIANGLE};
use crate::{arr, has_warning};
use serde_json::Value;
use talos_core::design_mesh::blend;

const CONSTRAINED: Placement = Placement {
    constraint: 0x77,
    ..PLAIN
};

fn left_out(scene: &Value) -> Vec<&str> {
    arr(&scene["warnings"])
        .iter()
        .map(|warning| warning.as_str().unwrap())
        .filter(|warning| warning.contains("left out"))
        .collect()
}

#[test]
fn objects_that_cannot_be_placed_or_decoded_leave_the_rest_unchanged() {
    let build = |broken: bool| {
        let mut project = Project::new(false, true);
        if broken {
            let bone = Placement {
                parent: 1,
                parent_kind: 7,
                ..PLAIN
            };
            let quaternion = Placement {
                rotation_mode: 0,
                ..PLAIN
            };
            let loose = |parent| Placement { parent, ..PLAIN };
            project.object(4, "OBRig.arm", 10, CONSTRAINED);
            project.object(5, "OBRig.hand", 10, loose(4));
            project.object(6, "OBBone", 10, bone);
            project.object(7, "OBSpun", 10, quaternion);
            project.object(8, "OBLoopA", 10, loose(9));
            project.object(9, "OBLoopB", 10, loose(8));
            project.object(12, "OBEmptyRun", 13, PLAIN);
            project.object(14, "OBBadSlot", 15, PLAIN);
            let vast = Placement {
                scale: [3e38; 3],
                ..PLAIN
            };
            project.object(16, "OBVast", 17, vast);
        }
        project.object(1, "OBFirst", 10, PLAIN);
        project.object(2, "OBSecond", 11, PLAIN);
        project.mesh(10, "MEFirst", 0, &TRIANGLE);
        project.mesh(11, "MESecond", 0, &TRIANGLE);
        if broken {
            project.mesh_header(13, "MEEmptyRun", 2, [3, 1, 3], 1);
            let slots = Slots {
                storage: 0,
                values: &[0, 5],
            };
            project.mesh_with(15, "MEBadSlot", &[0], &TRIANGLE, 2, Some(slots));
            project.mesh(17, "MEVast", 0, &[0., 0., 0., 1., 0., 0., 0., 2., 0.]);
        }
        blend::scene(&project.finish()).unwrap()
    };
    let (clean, scene) = (build(false), build(true));
    assert_eq!(scene["objects"], clean["objects"]);
    assert_eq!(scene["geometry"], clean["geometry"]);
    assert!(left_out(&clean).is_empty());
    let constraint = "its placement is driven by a constraint, \
                      and constrained objects have no saved world transform.";
    let bone = "its placement is driven by a bone or vertex, \
                and such parented objects have no saved world transform.";
    assert_eq!(
        left_out(&scene),
        [
            format!("\"Rig.arm\" was left out: {constraint}"),
            format!(
                "\"Rig.hand\" was left out: it follows \"Rig.arm\", which cannot be placed ({}).",
                constraint.trim_end_matches('.')
            ),
            format!("\"Bone\" was left out: {bone}"),
            "\"Spun\" was left out: its placement uses a rotation mode other than XYZ Euler."
                .into(),
            "\"LoopA\" was left out: its parent chain is circular.".into(),
            "\"LoopB\" was left out: its parent chain is circular.".into(),
            "\"EmptyRun\" was left out: unresolved Blender data address within its datablock."
                .into(),
            "\"BadSlot\" was left out: its faces use a material slot that the mesh does not have."
                .into(),
            "\"Vast\" was left out: one of its vertices has no finite position.".into(),
        ]
    );
}

#[test]
fn only_the_first_twenty_left_out_objects_are_named() {
    for (extra, last) in [
        (0, None),
        (1, Some("And 1 more object was left out.")),
        (3, Some("And 3 more objects were left out.")),
    ] {
        let mut project = Project::new(false, true);
        for number in 0..20 + extra {
            let name = format!("OBPart{number}");
            project.object(100 + number, &name, 10, CONSTRAINED);
        }
        project.object(1, "OBShown", 10, PLAIN);
        project.mesh(10, "MEPart", 0, &TRIANGLE);
        let scene = blend::scene(&project.finish()).unwrap();
        let warnings = left_out(&scene);
        assert_eq!(warnings.len(), 20 + usize::from(extra > 0));
        assert!(warnings[19].starts_with("\"Part19\" was left out"));
        assert_eq!(warnings.get(20).copied(), last);
    }
}

#[test]
fn a_file_without_any_placeable_object_reports_the_first_reason() {
    let mut project = Project::new(false, true);
    project.object(1, "OBRig.arm", 10, CONSTRAINED);
    project.object(2, "OBDangling", 99, PLAIN);
    project.mesh(10, "MEPart", 0, &TRIANGLE);
    let error = blend::scene(&project.finish()).unwrap_err();
    assert!(error.starts_with(
        "no mesh object could be shown. \"Rig.arm\" was left out: \
         its placement is driven by a constraint"
    ));
}

#[test]
fn left_out_vertices_are_not_charged_to_later_objects() {
    let mut positions = TRIANGLE.to_vec();
    positions.resize(3 * 400_000, 0.);
    let build = |slot: i32| {
        let mut project = Project::new(false, true);
        project.object(1, "OBLarge", 10, PLAIN);
        project.object(2, "OBAlsoLarge", 11, PLAIN);
        let slots = Slots {
            storage: 1,
            values: &[slot],
        };
        project.mesh_with(10, "MELarge", &[0], &positions, 1, Some(slots));
        project.mesh(11, "MEAlsoLarge", 0, &positions);
        blend::scene(&project.finish())
    };
    let scene = build(3).unwrap();
    assert_eq!(arr(&scene["objects"]).len(), 1);
    assert_eq!(scene["objects"][0]["name"], "AlsoLarge");
    assert!(build(0)
        .unwrap_err()
        .contains("source vertex work exceeds the scene limit"));
}

#[test]
fn a_material_index_stored_once_applies_to_every_face() {
    let build = |storage: u8| {
        let mut project = Project::new(false, true);
        project.object(1, "OBPart", 10, PLAIN);
        project.object(2, "OBPlain", 11, PLAIN);
        let slots = Slots {
            storage,
            values: &[1],
        };
        project.mesh_with(10, "MEPart", &[20, 21], &TRIANGLE, 2, Some(slots));
        project.mesh(11, "MEPlain", 20, &TRIANGLE);
        project.material(20, "MARed", [0.1; 3], [1., 0., 0.]);
        project.material(21, "MABlue", [0.2; 3], [0., 0., 1.]);
        blend::scene(&project.finish()).unwrap()
    };
    let scene = build(1);
    assert_eq!(arr(&scene["objects"]).len(), 2);
    assert_eq!(scene["objects"][0]["material"], "Blue");
    assert_eq!(scene["objects"][0]["triangle_count"], 2);
    assert_eq!(scene["objects"][0]["properties"]["material_slot"], 1);
    let unknown = build(2);
    assert_eq!(arr(&unknown["objects"]).len(), 1);
    assert!(has_warning(
        &unknown,
        "\"Part\" was left out: unsupported Blender attribute storage."
    ));
}
