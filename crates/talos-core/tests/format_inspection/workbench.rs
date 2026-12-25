use talos_core::formats::{Confidence, Limits, Metadata, ReferenceState, Status, WarningCode};

use super::support::{
    assert_unknown, entry, inspect, inspect_among, inspect_with, json, warns, zip, zip_entries,
};

const PROJECT: &[u8] = b"<?xml version=\"1.0\"?><Project>\
    <framework-build-version>24.1.144</framework-build-version><Items/></Project>";

#[test]
fn a_project_is_confirmed_by_its_companion_folder() {
    let tracked = [
        "sim/duct.wbpj",
        "sim/duct_files/dp0/FFF/Fluent/run.cas.h5",
        "sim/duct_files/dp0/SYS/MECH/file.rst",
        "sim/duct_files/dp0/global/MECH/SYS.mechdb",
        "sim/duct_files/dp1/SYS/MECH/file.rst",
        "sim/duct_files/_ProjectScratch/tmp.rst",
        "sim/duct_files/.lock",
        "link:sim/duct_files/dp0/outside",
        "sim/duct_filesystem/dp7/SYS/x.rst",
    ];
    let report = inspect_among("sim/duct.wbpj", PROJECT, &tracked);
    assert_eq!(report.confidence, Confidence::Confirmed);
    assert_eq!(report.format_version.as_deref(), Some("24.1.144"));
    assert!(warns(&report, WarningCode::BlockedReference));
    assert_eq!(report.references[0].state, ReferenceState::Resolved);
    let Metadata::Workbench(project) = &report.metadata else {
        panic!("{:?}", report.metadata);
    };
    assert_eq!(project.container_encoding, "xml");
    assert_eq!(project.root_element.as_deref(), Some("Project"));
    assert_eq!(project.design_points, ["dp0", "dp1"]);
    assert_eq!(project.system_folders, ["dp0/FFF", "dp0/SYS", "dp1/SYS"]);
    assert_eq!(project.member_count, 4);
    assert_eq!(project.member_suffixes["rst"], 2);
    assert_eq!(project.member_candidates["ansys/fluent-case-hdf5"], 1);
}

#[test]
fn a_project_without_its_folder_stays_a_candidate() {
    let report = inspect_among("sim/duct.wbpj", PROJECT, &["sim/duct.wbpj"]);
    assert_eq!(report.confidence, Confidence::Candidate);
    assert_eq!(report.references[0].state, ReferenceState::Missing);
    let opaque = json(&inspect("duct.wbpj", b"\0\x01opaque"));
    assert_eq!(opaque["confidence"], "candidate");
    assert_eq!(opaque["metadata"]["container_encoding"], "opaque");
    assert_eq!(opaque["format_version"], serde_json::Value::Null);
    assert_unknown("duct.wbpj", b"");
}

#[test]
fn an_archive_needs_one_root_project_with_files() {
    let members: [(&str, &[u8]); 4] = [
        ("duct.wbpj", PROJECT),
        ("duct_files/dp0/SYS/MECH/file.rst", b"result"),
        ("duct_files/dp0/FFF/Fluent/run.msh.h5", b"mesh"),
        ("duct_files/user_files/notes.txt", b"notes"),
    ];
    let report = inspect("duct.wbpz", &zip(&members));
    assert_eq!(report.confidence, Confidence::Confirmed);
    assert_eq!(report.format_version.as_deref(), Some("24.1.144"));
    let Metadata::WorkbenchArchive(archive) = &report.metadata else {
        panic!("{:?}", report.metadata);
    };
    assert_eq!(archive.project_name, "duct");
    assert_eq!(archive.archive_entries, 4);
    assert!(archive.includes_results && archive.includes_user_files);
    assert_eq!(archive.project.design_points, ["dp0"]);

    assert_unknown("duct.wbpz", &zip(&members[..1]));
    assert_unknown("duct.wbpz", &zip(&members[1..]));
    let mut two = members.to_vec();
    two.push(("other.wbpj", PROJECT));
    assert_unknown("duct.wbpz", &zip(&two));
}

#[test]
fn hostile_archives_keep_facts_without_expanding_members() {
    let mut project = entry("duct.wbpj", PROJECT);
    project.declared = Some(u32::MAX - 1);
    let hostile = zip_entries(&[
        project,
        entry("../evil.wbpj", PROJECT),
        entry("duct_files/dp0/SYS/a.rst", b"x"),
    ]);
    let report = inspect("duct.wbpz", &hostile);
    assert_eq!(report.status, Status::Invalid);
    assert!(warns(&report, WarningCode::UnsafePath));
    assert!(warns(&report, WarningCode::Limit));
    assert_eq!(report.format_version, None);

    let one = Limits {
        archive_entries: 2,
        ..Limits::default()
    };
    let report = inspect_with("duct.wbpz", &hostile, &one);
    assert_eq!(report.confidence, Confidence::Candidate);
    assert!(warns(&report, WarningCode::Limit));
}
