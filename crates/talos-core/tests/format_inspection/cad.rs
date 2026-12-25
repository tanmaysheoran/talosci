use std::time::Duration;

use talos_core::formats::{Confidence, Limits, Metadata, ReferenceState, Status, WarningCode};

use super::support::{assert_unknown, inspect, inspect_among, inspect_with, json, warns};

const STEP: &str = "ISO-10303-21;\nHEADER;
FILE_DESCRIPTION(('plate; assembly'),'2;1');
FILE_NAME('C:\\\\work\\\\plate.stp','2026-01-02T03:04:05',('A'),('B'),'writer 1','CAD 7','');
FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }'));
ENDSEC;\nDATA;
#1=PRODUCT('p1','Plate #42','',(#2));
#2=PRODUCT_CONTEXT('',#1,'');
#3=NEXT_ASSEMBLY_USAGE_OCCURRENCE('1','','',#1,#1,$);
#4=NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','','',#1,#1,$);
#5=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#6=MANIFOLD_SOLID_BREP('',#1);
#7=DOCUMENT_FILE('bolt.stp','','',#1,'',$);
#8=DOCUMENT_FILE('/srv/cad/nut.stp','','',#1,'',$);
ENDSEC;\nEND-ISO-10303-21;\n";

#[test]
fn step_reports_schema_products_units_and_external_files() {
    let report = inspect_among("cad/plate.stp", STEP.as_bytes(), &["cad/bolt.stp"]);
    assert_eq!(report.confidence, Confidence::Confirmed);
    assert_eq!(report.status, Status::Ok, "{:?}", report.warnings);
    assert_eq!(report.format_id, Some("cad/step"));
    let version = "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF";
    assert_eq!(report.format_version.as_deref(), Some(version));
    assert_eq!(report.units.length.as_deref(), Some("mm"));
    let Metadata::Step(step) = &report.metadata else {
        panic!("{:?}", report.metadata);
    };
    assert_eq!(step.file_name.as_deref(), Some("plate.stp"));
    assert_eq!(step.originating_system.as_deref(), Some("CAD 7"));
    assert_eq!(step.products.items, ["Plate #42"]);
    assert_eq!((step.entities, step.solids), (8, 1));
    assert_eq!(
        (step.assembly_occurrences, step.dangling_references),
        (2, 0)
    );
    let states: Vec<_> = report
        .references
        .iter()
        .map(|r| (&*r.name, r.state))
        .collect();
    let expected = [
        ("bolt.stp", ReferenceState::Resolved),
        ("nut.stp", ReferenceState::Blocked),
    ];
    assert_eq!(states, expected);
}

#[test]
fn step_damage_is_partial_and_foreign_schemas_are_rejected() {
    let dangling = inspect("a.step", STEP.replace("('',#1);", "('',#42);").as_bytes());
    assert_eq!(dangling.status, Status::Partial);
    assert_eq!(json(&dangling)["metadata"]["dangling_references"], 1);

    let truncated = inspect("a.step", &STEP.as_bytes()[..STEP.len() - 30]);
    assert_eq!(truncated.confidence, Confidence::Confirmed);
    assert_eq!(truncated.status, Status::Partial);
    assert!(warns(&truncated, WarningCode::InvalidRecord));

    let mixed = STEP.replace(
        "#6=",
        "#9=(CONVERSION_BASED_UNIT('INCH',#1)LENGTH_UNIT()NAMED_UNIT(#1));\n#6=",
    );
    let mixed = inspect("a.step", mixed.as_bytes());
    assert_eq!(mixed.units.length, None);
    assert!(warns(&mixed, WarningCode::Ambiguous));

    let same = STEP.replace(
        "#6=",
        "#9=(CONVERSION_BASED_UNIT('Millimetre',#1)LENGTH_UNIT()NAMED_UNIT(#1));\n#6=",
    );
    let same = inspect("a.step", same.as_bytes());
    assert_eq!(same.units.length.as_deref(), Some("mm"));
    assert!(!warns(&same, WarningCode::Ambiguous));

    let ifc = STEP.replace("AP242_MANAGED", "IFC4 AP242_MANAGED");
    assert_unknown("a.step", ifc.as_bytes());
    assert_unknown("a.step", b"solid step\n");
    assert_unknown("a.step", b"");
}

#[test]
fn structure_is_recognized_without_a_matching_name() {
    let report = inspect("notes.txt", STEP.as_bytes());
    assert_eq!(report.format_id, Some("cad/step"));
    assert!(!warns(&report, WarningCode::Contradicted));
    let mut renamed = binary_stl(&tetrahedron());
    renamed[..80].fill(0);
    let report = inspect("actually.step", &renamed);
    assert_eq!(report.format_id, Some("cad/stl"));
    assert!(warns(&report, WarningCode::Contradicted));
}

fn tetrahedron() -> Vec<[[f32; 3]; 3]> {
    let [o, x, y, z] = [[0., 0., 0.], [2., 0., 0.], [0., 3., 0.], [0., 0., 4.]];
    vec![[o, y, x], [o, x, z], [o, z, y], [x, y, z]]
}

fn binary_stl(faces: &[[[f32; 3]; 3]]) -> Vec<u8> {
    let mut bytes = b"solid header".to_vec();
    bytes.resize(80, 0);
    bytes.extend((faces.len() as u32).to_le_bytes());
    for face in faces {
        bytes.extend([0; 12]);
        bytes.extend(face.iter().flatten().flat_map(|value| value.to_le_bytes()));
        bytes.extend([0; 2]);
    }
    bytes
}

fn ascii_stl(faces: &[[[f32; 3]; 3]]) -> String {
    let mut text = "solid tetra\r\n".to_string();
    for face in faces {
        text += "facet normal 0 0 0\r\n outer loop\r\n";
        for [x, y, z] in face {
            text += &format!("  vertex {x} {y} {z}\r\n");
        }
        text += " endloop\r\nendfacet\r\n";
    }
    text + "endsolid tetra"
}

#[test]
fn stl_encodings_agree_on_faces_and_bounds() {
    let faces = tetrahedron();
    let binary = json(&inspect("part.STL", &binary_stl(&faces)));
    let ascii = json(&inspect("part.stl", ascii_stl(&faces).as_bytes()));
    assert_eq!(binary["metadata"]["encoding"], "binary");
    assert_eq!(ascii["metadata"]["encoding"], "ascii");
    assert_eq!(ascii["metadata"]["solids"]["items"][0], "tetra");
    for report in [&binary, &ascii] {
        assert_eq!(report["status"], "ok", "{report}");
        assert_eq!(report["metadata"]["triangles"], 4);
        let bounds = serde_json::json!([[0.0, 0.0, 0.0], [2.0, 3.0, 4.0]]);
        assert_eq!(report["metadata"]["bounds"], bounds);
        assert_eq!(report["units"]["length"], serde_json::Value::Null);
    }
}

#[test]
fn stl_flags_bad_faces_and_rejects_wrong_sizes() {
    let mut faces = tetrahedron();
    faces.push([[1.0; 3]; 3]);
    faces.push([[f32::NAN; 3]; 3]);
    let report = json(&inspect("part.stl", &binary_stl(&faces)));
    assert_eq!(report["status"], "partial");
    assert_eq!(report["metadata"]["degenerate_faces"], 1);
    assert_eq!(report["metadata"]["nonfinite_faces"], 1);
    assert_eq!(report["metadata"]["bounds"][1][2], 4.0);

    let empty = json(&inspect("part.stl", &binary_stl(&[])));
    assert_eq!(empty["metadata"]["bounds"], serde_json::Value::Null);

    let bytes = binary_stl(&tetrahedron());
    assert_unknown("part.stl", &bytes[..bytes.len() - 1]);
    assert_unknown("part.stl", b"\0\x01\xff opaque");
    assert_eq!(inspect("part.stlx", &bytes).format_id, Some("cad/stl"));
    assert_unknown("part.stlx", b"opaque");

    let text = ascii_stl(&tetrahedron());
    let fourth = text.replacen(" endloop", "  vertex 0 0 0\r\n endloop", 1);
    assert_unknown("part.stl", fourth.as_bytes());
}

#[test]
fn gmsh_and_fluent_meshes_share_a_suffix_but_not_a_header() {
    let mesh = b"$MeshFormat\n4.1 0 8\n$EndMeshFormat\n$PhysicalNames\n1\n2 7 \"inlet\"\n\
        $EndPhysicalNames\n$Nodes\n1 3 1 90\n2 1 0 3\n$EndNodes\n$Elements\n1 1 5 5\n$EndElements\n";
    let report = json(&inspect("plate.msh", mesh));
    assert_eq!(report["format_id"], "cfd/gmsh-mesh");
    assert_eq!(report["format_version"], "4.1");
    assert_eq!(report["status"], "ok", "{report}");
    assert_eq!(report["metadata"]["nodes"], 3);
    assert_eq!(report["metadata"]["elements"], 1);
    assert_eq!(report["metadata"]["physical_names"]["items"][0], "inlet");
    assert_eq!(report["warnings"], serde_json::json!([]));

    let misnamed = inspect("plate.stl", mesh);
    assert_eq!(misnamed.format_id, Some("cfd/gmsh-mesh"));
    assert!(warns(&misnamed, WarningCode::Contradicted));

    let future = json(&inspect(
        "plate.msh",
        b"$MeshFormat\n9.0 0 8\n$EndMeshFormat\n",
    ));
    assert_eq!(
        future["warnings"][0]["code"], "unsupported_version",
        "{future}"
    );
    assert_eq!(future["metadata"]["nodes"], serde_json::Value::Null);
    assert_unknown("plate.msh", b"MESH dimension 3\n");
}

#[test]
fn size_and_time_limits_stop_before_parsing() {
    let small = Limits {
        input_bytes: 10,
        ..Limits::default()
    };
    let report = inspect_with("a.step", STEP.as_bytes(), &small);
    assert_eq!(report.confidence, Confidence::Candidate);
    assert_eq!(report.status, Status::Unavailable);
    assert!(warns(&report, WarningCode::Limit));

    let expired = Limits {
        wall_time: Duration::ZERO,
        ..Limits::default()
    };
    let mesh = b"$MeshFormat\n2.2 0 8\n$EndMeshFormat\n";
    let report = inspect_with("a.msh", mesh, &expired);
    assert_eq!(report.status, Status::Partial);
    assert!(warns(&report, WarningCode::Limit));
}
