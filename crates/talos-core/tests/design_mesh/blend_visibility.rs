use crate::arr;
use crate::blend_datablocks_fixture::{Placement, Project, PLAIN, TRIANGLE};
use serde_json::Value;
use talos_core::design_mesh::blend;

const LAYER: u64 = 0x60;
const SCENE: u64 = 0x50;

fn project(version: u32, objects: &[(u64, u8)]) -> Project {
    let mut project = Project::versioned(false, version);
    for &(address, restrictions) in objects {
        let placement = Placement {
            restrictions,
            ..PLAIN
        };
        project.object(address, &format!("OBPart{address}"), 10, placement);
    }
    project.mesh(10, "MEPart", 0, &TRIANGLE);
    project
}

fn hidden(project: Project) -> Vec<Value> {
    marks(&project.finish())
}

fn marks(bytes: &[u8]) -> Vec<Value> {
    let scene = blend::scene(bytes).unwrap();
    arr(&scene["objects"])
        .iter()
        .map(|object| object["properties"]["viewport_hidden"].clone())
        .collect()
}

#[test]
fn objects_hidden_in_the_current_view_layer_are_marked() {
    for (version, flags) in [
        (280, [0b0010, 0b1_0000, 0]),
        (281, [0b1_0010, 0b0010, 0]),
        (405, [0b1101_0110, 0b1100_0010, 0b1000_0000]),
        (503, [0b1101_0110, 0b1100_0010, 0b1000_0000]),
    ] {
        let mut project = project(version, &[(1, 0), (2, 0), (3, 0), (4, 0)]);
        project.current_scene(SCENE, LAYER);
        project.scene(
            SCENE,
            LAYER,
            &[(1, flags[0], 0x62), (2, flags[1], 0x63), (3, flags[2], 0)],
        );
        project.scene(0x51, LAYER, &[(4, 0xff, 0)]);
        assert_eq!(
            hidden(project),
            [Value::Null, true.into(), true.into(), true.into()],
            "{version}"
        );
    }
}

#[test]
fn every_part_can_be_hidden() {
    let mut project = project(503, &[(1, 0), (2, 1)]);
    project.current_scene(SCENE, LAYER);
    project.scene(SCENE, LAYER, &[]);
    assert_eq!(hidden(project), [Value::from(true), true.into()]);
}

#[test]
fn visibility_is_unstated_when_the_view_layer_cannot_be_read() {
    let objects = [(1, 0), (2, 0b101), (3, 0b110)];
    let expected = [Value::Null, true.into(), Value::Null];
    assert_eq!(hidden(project(503, &objects)), expected);
    let mut absent = project(503, &objects);
    absent.current_scene(0x52, LAYER);
    absent.scene(SCENE, LAYER, &[]);
    assert_eq!(hidden(absent), expected);
    let mut misplaced = project(503, &objects);
    misplaced.current_scene(SCENE, 0x59);
    misplaced.scene(SCENE, LAYER, &[]);
    assert_eq!(hidden(misplaced), expected);
    let mut circular = project(503, &objects);
    circular.current_scene(SCENE, LAYER);
    circular.scene(SCENE, LAYER, &[(1, 0, 0x61)]);
    assert_eq!(hidden(circular), expected);
    let mut unusual = project(503, &objects);
    unusual.current_scene(SCENE, LAYER);
    unusual.scene(SCENE, LAYER, &[]);
    let mut bytes = unusual.finish();
    assert_eq!(marks(&bytes), [Value::from(true), true.into(), true.into()]);
    let member = b"*cur_view_layer";
    let at = bytes.windows(member.len()).position(|w| w == member);
    bytes[at.unwrap()] = b'x';
    assert_eq!(marks(&bytes), expected);
}

#[test]
fn releases_before_view_layers_state_only_the_object_restriction() {
    let mut project = project(279, &[(1, 0), (2, 1), (3, 0b110)]);
    project.current_scene(SCENE, LAYER);
    project.scene(SCENE, LAYER, &[]);
    assert_eq!(hidden(project), [Value::Null, true.into(), Value::Null]);
}
