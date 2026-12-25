use talos_core::formats::{Confidence, Limits, Metadata, Status, WarningCode};

use super::support::{assert_unknown, gzip, inspect, inspect_with, json, warns};

const MESH: &str = "(0 \"fluent24.1.0  build-id: 1\")\n(2 2)\n(10 (0 1 4 0))
(10 (1 1 4 1 2)(\n0 0\n1 0\n1 1\n0 1\n))\n(12 (0 1 1 0))\n(12 (2 1 1 1 3))
(13 (0 1 4 0))\n(13 (3 1 4 3 2)(\n1 2 1 0\n2 3 1 0\n3 4 1 0\n4 1 1 0\n))
(45 (2 fluid air)())\n(45 (3 wall side)())\n";

#[test]
fn case_and_mesh_differ_by_solver_settings() {
    let mesh = json(&inspect("box.msh", MESH.as_bytes()));
    assert_eq!(mesh["format_id"], "ansys/fluent-mesh", "{mesh}");
    assert_eq!(mesh["status"], "ok");
    assert_eq!(mesh["format_version"], "24.1.0");

    let case = format!("{MESH}(37 (\n(define (x) \"(\")(flow-time 0.5)))\n");
    for (name, bytes) in [
        ("box.cas", case.clone().into_bytes()),
        ("box.cas.gz", gzip(case.as_bytes())),
        ("box.msh", case.replace('\n', "\r\n").into_bytes()),
    ] {
        let report = inspect(name, &bytes);
        assert_eq!(report.format_id, Some("ansys/fluent-case"), "{name}");
        assert_eq!(report.status, Status::Ok, "{:?}", report.warnings);
        let Metadata::Fluent(case) = &report.metadata else {
            panic!("{:?}", report.metadata);
        };
        assert_eq!(case.dimension, Some(2));
        let counts = (case.node_count, case.cell_count, case.face_count);
        assert_eq!(counts, (Some(4), Some(1), Some(4)));
        assert_eq!((case.zones[1].kind.as_str(), case.zones[1].id), ("wall", 3));
        assert_eq!(case.compression, name.ends_with(".gz").then_some("gzip"));
    }
}

#[test]
fn data_lists_known_fields_and_keeps_unknown_ids_numeric() {
    let data = "(0 \"fluent24.1.0\")\n(33 (1 4 4))\n(300 (1 2 1 0 1 1 1)(\n101325\n))
(300 (999 2 1 0 1 1 1)(\n7\n))\n(37 ((flow-time 0.25)))\n";
    let report = inspect("run.dat", data.as_bytes());
    assert_eq!(report.format_id, Some("ansys/fluent-data"));
    assert!(warns(&report, WarningCode::MissingReference));
    let report = json(&report);
    let fields = &report["metadata"]["fields"];
    assert_eq!(fields[0]["name"], "pressure");
    assert_eq!(fields[1]["id"], 999);
    assert_eq!(fields[1]["name"], serde_json::Value::Null);
    assert_eq!(report["metadata"]["cell_count"], 1);
    assert_eq!(report["metadata"]["flow_time"], 0.25);
}

#[test]
fn binary_sections_report_precision_without_large_allocations() {
    let mut bytes = b"(2 3)\n(3010 (1 1 FFFFFFFF 1 3)(".to_vec();
    bytes.extend([0x28, 0x29, 0x22, 0, 255]);
    bytes.extend(b")\nEnd of Binary Section   3010)\n(12 (0 1 2 0))\n");
    let report = json(&inspect("big.msh", &bytes));
    assert_eq!(report["metadata"]["precision"], "double", "{report}");
    assert_eq!(report["metadata"]["node_count"], u32::MAX);
    assert_eq!(report["status"], "ok");
}

#[test]
fn shared_data_names_never_confirm_other_solvers() {
    for text in [
        "/batch\n/wb,file,start\n",
        "BEGIN BULK\nGRID,1,,0.,0.,0.\n",
        "TITLE = \"flow\"\nVARIABLES = \"X\"\n",
        "NACA 0012\n1.0 0.0\n",
        "(define mesh 1)\n",
        "(0 \"only a comment\")\n",
        "",
    ] {
        assert_unknown("run.dat", text.as_bytes());
    }
    assert_unknown("run.dat.gz", &gzip(b"BEGIN BULK\n"));
    assert_eq!(
        inspect("log.gz", &gzip(b"text")).confidence,
        Confidence::Unknown
    );
}

#[test]
fn truncation_unknown_sections_and_expansion_are_reported() {
    let cut = inspect("box.msh", &MESH.as_bytes()[..MESH.len() - 8]);
    assert_eq!(cut.format_id, Some("ansys/fluent-mesh"));
    assert_eq!(cut.status, Status::Partial);

    let extra = inspect("box.msh", format!("{MESH}(777 (1 2)(3))\n").as_bytes());
    assert_eq!(json(&extra)["metadata"]["unknown_sections"]["777"], 1);
    assert!(warns(&extra, WarningCode::UnsupportedVersion));

    let tight = Limits {
        expanded_bytes: 64,
        ..Limits::default()
    };
    let report = inspect_with("box.msh.gz", &gzip(MESH.as_bytes()), &tight);
    assert_eq!(report.format_id, None);
    assert_eq!(report.confidence, Confidence::Candidate);
    assert!(warns(&report, WarningCode::Limit));
}
