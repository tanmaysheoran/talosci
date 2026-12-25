use super::scene;
use serde_json::Value;

pub(super) const PLANE: &str = r#"//Maya ASCII 2024 scene
currentUnit -l millimeter -a degree;
createNode transform -n "assembly";
    setAttr ".t" -type "double3" 10 0 0;
    setAttr ".r" -type "double3" 0 90 0;
createNode transform -n "panel" -p "assembly";
    setAttr ".tx" 1;
    setAttr ".s" -type "double3" 2 1 1;
createNode mesh -n "panelShape" -p "panel";
    setAttr -s 6 ".vt[0:5]" -type "float3" 0 0 1 1 0 1 2 0 1 0 0 0 1 0 0 2 0 0;
    setAttr ".ed[0:6]" 0 1 0 1 4 0 4 3 0 3 0 0 1 2 0 2 5 0 5 4 0;
    setAttr ".fc[0:1]" -type "polyFaces"
        f 4 0 1 2 3
        mu 0 4 0 1 4 3
        f 4 4 5 6 -2
        mu 0 4 1 2 5 4;
    setAttr ".iog[0].og[3].gcl" -type "componentList" 1 "f[1]";
createNode script -n "inert";
    setAttr ".b" -type "string" "createNode mesh -n \"ignored\"; /* inert */";
createNode standardSurface -n "red";
    setAttr ".bc" -type "float3" 1 0 0;
createNode standardSurface -n "blue";
    setAttr ".bc" -type "float3" 0 0 1;
createNode shadingEngine -n "redSG";
createNode shadingEngine -n "blueSG";
connectAttr "red.oc" "redSG.ss";
connectAttr "blue.oc" "blueSG.ss";
connectAttr "panelShape.iog" "redSG.dsm" -na;
connectAttr "panelShape.iog.og[3]" "blueSG.dsm" -na;
"#;

#[test]
fn stored_faces_keep_source_materials_transforms_and_inert_scripts() {
    let value = scene(PLANE.as_bytes()).unwrap();
    let objects = value["objects"].as_array().unwrap();
    assert_eq!(value["units"], "mm");
    assert_eq!(objects.len(), 2);
    assert_eq!(objects[0]["id"], "|assembly|panel|panelShape#f0");
    assert_eq!(objects[0]["triangle_count"], 2);
    assert_eq!(objects[0]["material"], "red");
    assert_eq!(objects[1]["first_triangle"], 2);
    assert_eq!(objects[1]["triangle_count"], 2);
    assert_eq!(objects[1]["material"], "blue");
    assert_eq!(
        objects[1]["properties"]["source_color_b"].as_f64(),
        Some(1.0)
    );
    let positions = numbers(&value["geometry"]["positions"]);
    let bounds = positions.chunks_exact(3).fold(
        ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]),
        |(min, max), p| {
            (
                std::array::from_fn(|i| min[i].min(p[i])),
                std::array::from_fn(|i| max[i].max(p[i])),
            )
        },
    );
    assert_eq!(bounds, ([10., 0., -5.], [11., 0., -1.]));
    let colors = numbers(&value["geometry"]["vertex_colors"]);
    assert_eq!(colors.len(), 8 * 3);
    let indices = numbers(&value["geometry"]["indices"]);
    for (id, index) in indices.into_iter().enumerate() {
        let at = index as usize * 3;
        let color = if id < 6 { [1., 0., 0.] } else { [0., 0., 1.] };
        assert_eq!(colors[at..at + 3], color);
    }
    assert!(value["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|warn| warn.as_str().unwrap().contains("inert")));
}

#[test]
fn malformed_or_unsupported_topology_does_not_become_geometry() {
    for (needle, replacement) in [
        ("-s 6", "-s 999999999999"),
        (".vt[0:5]", ".vt[0:99999999999]"),
        ("f 4 0 1 2 3", "f 999999999999 0 1 2 3"),
        ("f 4 0 1 2 3", "f 4 0 1 2 -3"),
        ("f 4 0 1 2 3", "f 4 0 1 2 999"),
        ("0 0 1 1 0 1", "NaN 0 1 1 0 1"),
        ("f 4 0 1 2 3", "f 4 0 1 2 3 h 3 1 2 3"),
    ] {
        let changed = PLANE.replace(needle, replacement);
        assert_ne!(PLANE, changed);
        assert!(
            scene(changed.as_bytes()).is_err(),
            "{needle} -> {replacement}"
        );
    }
    let input = format!("{PLANE}\nconnectAttr \"unknown.out\" \"panelShape.i\";");
    assert!(scene(input.as_bytes()).is_err());
    let cycle = format!(
        "{PLANE}\ncreateNode groupParts -n \"cycle\";\n\
         connectAttr \"cycle.og\" \"cycle.ig\";\n\
         connectAttr \"cycle.og\" \"panelShape.i\";"
    );
    assert!(scene(cycle.as_bytes()).is_err());
}

#[test]
fn maya_build_version_header_is_accepted() {
    let source = PLANE.replacen("Maya ASCII 2024", "Maya ASCII 2018ff08", 1);
    assert!(scene(source.as_bytes()).is_ok());
}

#[test]
fn concave_faces_are_triangulated_instead_of_filling_the_notch() {
    let points = [
        [0., 0., 0.],
        [2., 0., 0.],
        [2., 2., 0.],
        [1., 1., 0.],
        [0., 2., 0.],
    ];
    let triangles = super::triangulate::polygon(&points, &[0, 1, 2, 3, 4]).unwrap();
    assert_eq!(triangles.len(), 3);
    let double_area: f64 = triangles
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|id| points[id]);
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            assert!(area > 0.);
            area
        })
        .sum();
    assert_eq!(double_area, 6.);
    assert!(super::triangulate::polygon(&points, &[0, 2, 4, 1]).is_err());
}

#[test]
fn unsupported_branch_leaves_other_meshes_visible() {
    let extra = r#"createNode mesh -n "evaluated";
createNode polyCube -n "box";
connectAttr "box.out" "evaluated.i";
"#;
    let value = scene(format!("{PLANE}\n{extra}").as_bytes()).unwrap();
    assert_eq!(value["objects"].as_array().unwrap().len(), 2);
    assert!(value["warnings"].as_array().unwrap().iter().any(|warn| warn
        .as_str()
        .unwrap()
        .contains("unsupported construction history")));
}

#[test]
fn invalid_shading_components_do_not_fall_back_to_the_wrong_material() {
    let scene_text = PLANE.replace("1 \"f[1]\"", "1 \"f[0:999999999999]\"");
    let value = scene(scene_text.as_bytes()).unwrap();
    let objects = value["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 1);
    assert!(objects[0].get("material").is_none());
    assert_eq!(objects[0]["triangle_count"], 4);
    assert!(value["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|warn| warn.as_str().unwrap().contains("Unresolved Maya face")));
}

fn with_default_group(group: &str) -> String {
    PLANE
        .replace(&format!("createNode shadingEngine -n \"{group}\";\n"), "")
        .replace(group, ":initialShadingGroup")
}

fn assert_materials(source: &str, expected: [&str; 2]) -> Value {
    let value = scene(source.as_bytes()).unwrap();
    let objects = value["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 2, "{}", value["warnings"]);
    for (object, name) in objects.iter().zip(expected) {
        assert_eq!(object["material"], name);
    }
    value
}

#[test]
fn default_group_keeps_whole_object_and_face_assignments() {
    for (group, object) in [("redSG", 0), ("blueSG", 1)] {
        let value = assert_materials(&with_default_group(group), ["red", "blue"]);
        assert_eq!(
            value["objects"][object]["properties"]["shading_group"],
            "initialShadingGroup"
        );
        let colors = numbers(&value["geometry"]["vertex_colors"]);
        assert_eq!(colors[..3], [1., 0., 0.]);
        assert_eq!(colors[colors.len() - 3..], [0., 0., 1.]);
    }
}

#[test]
fn component_only_default_link_preserves_explicit_surface_memberships() {
    let scene = format!(
        "{PLANE}\nconnectAttr \"panelShape.ciog.cog[0]\" \":initialShadingGroup.dsm\" -na;"
    );
    let value = assert_materials(&scene, ["red", "blue"]);
    assert!(!value["warnings"].to_string().contains("Ambiguous"));
}

#[test]
fn unsaved_default_shaders_are_reported() {
    let link = "connectAttr \"red.oc\" \":initialShadingGroup.ss\";";
    for (replacement, warning) in [
        ("", "default shading group has no saved surface shader"),
        (
            "connectAttr \":lambert1.oc\" \":initialShadingGroup.ss\";",
            "surface shader is not defined",
        ),
    ] {
        let source = with_default_group("redSG");
        assert!(source.contains(link));
        let value = assert_materials(
            &source.replace(link, replacement),
            ["initialShadingGroup", "blue"],
        );
        assert!(value["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warn| warn.as_str().unwrap().contains(warning)));
    }
}

#[test]
fn many_default_group_members_do_not_exhaust_connections() {
    let mut source = with_default_group("redSG");
    for index in 0..1100 {
        source.push_str(&format!(
            "createNode mesh -n \"empty{index}\" -p \"panel\";\n\
             connectAttr \"empty{index}.iog\" \":initialShadingGroup.dsm\" -na;\n\
             connectAttr \":initialShadingGroup.mwc\" \"empty{index}.iog.og[0].gco\";\n"
        ));
    }
    assert_materials(&source, ["red", "blue"]);
}

#[test]
fn removed_group_components_do_not_conflict_with_face_assignments() {
    let source = r#"//Maya ASCII 2024 scene
createNode transform -n "panel";
createNode mesh -n "panelShape" -p "panel";
createNode polyPlane -n "plane";
    setAttr ".sw" 2;
    setAttr ".sh" 1;
createNode groupId -n "baseId";
createNode groupId -n "faceId";
createNode groupParts -n "baseParts";
    setAttr ".ic" -type "componentList" 1 "f[0:1]";
    setAttr ".irc" -type "componentList" 1 "f[1]";
createNode groupParts -n "faceParts";
    setAttr ".ic" -type "componentList" 1 "f[1]";
createNode lambert -n "red";
    setAttr ".c" -type "float3" 1 0 0;
createNode lambert -n "blue";
    setAttr ".c" -type "float3" 0 0 1;
createNode shadingEngine -n "blueSG";
connectAttr "plane.out" "baseParts.ig";
connectAttr "baseId.id" "baseParts.gi";
connectAttr "baseParts.og" "faceParts.ig";
connectAttr "faceId.id" "faceParts.gi";
connectAttr "faceParts.og" "panelShape.i";
connectAttr "baseId.id" "panelShape.iog.og[0].gid";
connectAttr "faceId.id" "panelShape.iog.og[1].gid";
connectAttr "red.oc" ":initialShadingGroup.ss";
connectAttr "blue.oc" "blueSG.ss";
connectAttr "panelShape.iog.og[0]" ":initialShadingGroup.dsm" -na;
connectAttr "panelShape.iog.og[1]" "blueSG.dsm" -na;
"#;
    assert_materials(source, ["red", "blue"]);
    let invalid = source.replace(
        "\".irc\" -type \"componentList\" 1 \"f[1]\"",
        "\".irc\" -type \"componentList\" 1 \"f[9]\"",
    );
    let value = scene(invalid.as_bytes()).unwrap();
    assert_eq!(value["objects"].as_array().unwrap().len(), 1);
    assert!(value["objects"][0].get("material").is_none());
}

#[test]
#[ignore = "requires the external TALOS_MAYA_ASCII_SAMPLE fixture"]
fn real_color_test_scene() {
    let path = std::env::var_os("TALOS_MAYA_ASCII_SAMPLE").unwrap();
    let data = std::fs::read(path).unwrap();
    let value = scene(&data).unwrap();
    let objects = value["objects"].as_array().unwrap();
    assert_eq!(value["units"], "cm");
    assert_eq!(objects.len(), 24, "{}", value["warnings"]);
    assert_eq!(objects[0]["properties"]["generator"], "polyPlane1");
    assert_eq!(objects[0]["material"], "standardSurface2");
    assert_eq!(
        objects[0]["properties"]["specular_roughness"].as_f64(),
        Some(0.5)
    );
    assert_eq!(
        objects[0]["properties"]["maya_uuid"],
        "591D6000-000C-4A72-66FA-C62E000004CD"
    );
    assert_eq!(
        objects[1]["properties"]["dag_path"],
        "|pPlane2|pPlaneShape2"
    );
    assert_eq!(objects[12]["properties"]["generator"], "polyPlane2");
    let expected_colors = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 1.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 0.0],
        [0.2, 0.5, 0.5],
        [0.5, 0.2, 0.5],
        [0.5, 0.5, 0.2],
        [0.5, 0.2, 0.2],
        [0.2, 0.5, 0.2],
        [0.2, 0.2, 0.5],
    ];
    for (face, object) in objects[12..].iter().enumerate() {
        assert_eq!(object["properties"]["first_source_face"], face);
        assert_eq!(object["first_triangle"], (face + 12) * 2);
        assert_eq!(object["triangle_count"], 2);
        assert_eq!(object["material"], format!("standardSurface{}", face + 2));
        for (axis, field) in ["source_color_r", "source_color_g", "source_color_b"]
            .iter()
            .enumerate()
        {
            assert_eq!(
                object["properties"][field].as_f64(),
                Some(expected_colors[face][axis])
            );
        }
    }
    let colors = numbers(&value["geometry"]["vertex_colors"]);
    assert_eq!(&colors[..3], &[1., 0., 0.]);
    let points = numbers(&value["geometry"]["positions"]);
    let x: Vec<_> = points.iter().step_by(3).copied().collect();
    assert_eq!(x.iter().copied().fold(f64::INFINITY, f64::min), -6.);
    assert_eq!(x.iter().copied().fold(f64::NEG_INFINITY, f64::max), 6.);
}

fn numbers(value: &Value) -> Vec<f64> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_f64().unwrap())
        .collect()
}
