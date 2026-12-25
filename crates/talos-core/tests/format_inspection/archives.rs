use talos_core::formats::{Confidence, Limits, Metadata, Status, WarningCode};

use super::support::{
    assert_unknown, entry, inspect, inspect_among, inspect_with, json, warns, zip, zip_entries,
};

fn fusion_members() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("Manifest.dat", b"manifest"),
        ("FusionAssetName[Active]/BulkStream.dat", b"bulk"),
        ("FusionAssetName[Active]/MetaStream.dat", b"meta"),
        (
            "FusionAssetName[Active]/Breps.BlobParts/BREP.1.smbh",
            b"ASM BinaryFile4\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x07\x03Neu\x07\x07ASM 227",
        ),
        ("Previews/small.png", b"png"),
    ]
}

#[test]
fn fusion_design_needs_its_manifest_and_stream_pair() {
    let members = fusion_members();
    let report = inspect("car.f3d", &zip(&members));
    assert_eq!(report.confidence, Confidence::Confirmed);
    assert_eq!(report.status, Status::Partial);
    assert!(warns(&report, WarningCode::ProviderMissing));
    let Metadata::Fusion(design) = &report.metadata else {
        panic!("{:?}", report.metadata);
    };
    assert_eq!(design.design_streams, ["FusionAssetName[Active]"]);
    assert_eq!((design.brep_blobs, design.previews), (1, 1));
    assert_eq!(design.kernel.as_deref(), Some("ASM 227"));

    for missing in 0..3 {
        let mut members = members.clone();
        members.remove(missing);
        assert_unknown("car.f3d", &zip(&members));
    }
    assert_unknown("car.f3d", b"not an archive");
}

#[test]
fn fusion_packages_verify_each_design_and_never_guess_a_root() {
    let design = zip(&fusion_members());
    let single = json(&inspect("car.f3z", &zip(&[("root.f3d", &design)])));
    assert_eq!(single["format_id"], "native/fusion-archive", "{single}");
    assert_eq!(single["metadata"]["root_design"], "root.f3d");
    assert_eq!(single["references"][0]["state"], "embedded");

    let pair = zip(&[("a.f3d", &design), ("b.f3d", &design)]);
    let report = inspect("car.f3z", &pair);
    assert_eq!(report.confidence, Confidence::Confirmed);
    assert!(warns(&report, WarningCode::Ambiguous));
    assert_eq!(
        json(&report)["metadata"]["root_design"],
        serde_json::Value::Null
    );
    assert_eq!(json(&report)["metadata"]["verified_designs"], 2);

    let unnamed = inspect("bundle.zip", &pair);
    assert_eq!(unnamed.confidence, Confidence::Candidate);
    assert_unknown("car.f3z", &zip(&[("a.f3d", b"text")]));

    let shallow = Limits {
        archive_layers: 1,
        ..Limits::default()
    };
    let report = inspect_with("car.f3z", &pair, &shallow);
    assert_eq!(report.confidence, Confidence::Candidate);
    assert!(warns(&report, WarningCode::Limit));
}

const DOCUMENT: &str = r#"<?xml version='1.0' encoding='utf-8'?>
<Document SchemaVersion="4" ProgramVersion="1.0R39109 (Git)" FileVersion="1">
 <Properties Count="1"><Property name="Label" type="App::PropertyString">
  <String value="Gearbox &amp; lid"/></Property></Properties>
 <Objects Count="3"><Object type="Part::Box" name="Box" id="1"/>
  <Object type="App::Link" name="Link" id="2"/>
  <Object type="App::FeaturePython" name="Tool" id="3"/></Objects>
 <ObjectData Count="3">
  <Object name="Box"><Properties Count="2">
   <Property name="Label" type="App::PropertyString"><String value="Housing"/></Property>
   <Property name="Shape" type="Part::PropertyPartShape"><Part file="Box.brp"/></Property>
  </Properties></Object>
  <Object name="Link"><Properties Count="1">
   <Property name="LinkedObject" type="App::PropertyXLink">
    <XLink file="lib/bolt.FCStd" stamp="x" name="Body"/></Property></Properties></Object>
  <Object name="Tool"><Properties Count="1">
   <Property name="Proxy" type="App::PropertyPythonObject">
    <Python value="bnVsbA==" encoded="yes"/></Property></Properties></Object>
 </ObjectData></Document>"#;

#[test]
fn freecad_joins_objects_with_shapes_links_and_external_documents() {
    let members: [(&str, &[u8]); 3] = [
        ("Document.xml", DOCUMENT.as_bytes()),
        ("Box.brp", b"DBRep_DrawableShape"),
        ("GuiDocument.xml", b"<Document/>"),
    ];
    let report = inspect_among("cad/box.FCStd", &zip(&members), &["cad/lib/bolt.FCStd"]);
    assert_eq!(report.confidence, Confidence::Confirmed);
    assert_eq!(report.status, Status::Ok, "{:?}", report.warnings);
    assert_eq!(report.format_version.as_deref(), Some("1.0R39109 (Git)"));
    assert!(warns(&report, WarningCode::InertScript));
    let Metadata::FreeCad(document) = &report.metadata else {
        panic!("{:?}", report.metadata);
    };
    assert_eq!(document.label.as_deref(), Some("Gearbox & lid"));
    assert_eq!((document.object_count, document.links), (3, 1));
    assert_eq!(document.objects[0].label.as_deref(), Some("Housing"));
    assert_eq!(document.objects[0].shape_member.as_deref(), Some("Box.brp"));
    assert_eq!(document.objects[1].link.as_deref(), Some("Body"));
    assert!(document.has_gui_document && !document.has_thumbnail);
    assert_eq!(
        report.references[0].path.as_deref(),
        Some("cad/lib/bolt.FCStd")
    );

    let missing = inspect("box.FCStd", &zip(&members[..1]));
    assert_eq!(missing.status, Status::Partial);
    assert!(warns(&missing, WarningCode::MissingReference));
}

#[test]
fn freecad_rejects_other_xml_and_document_types() {
    let other = b"<Document><Properties/></Document>";
    assert_unknown("a.FCStd", &zip(&[("Document.xml", other)]));
    assert_unknown("a.FCStd", &zip(&[("word/document.xml", other)]));
    let entity = format!("<!DOCTYPE x [<!ENTITY e SYSTEM 'file:///etc/passwd'>]>{DOCUMENT}");
    let report = inspect("a.FCStd", &zip(&[("Document.xml", entity.as_bytes())]));
    assert_eq!(report.confidence, Confidence::Candidate);
    assert_eq!(report.format_id, None);
    assert!(warns(&report, WarningCode::UnsupportedVersion));
}

#[test]
fn archives_refuse_unsafe_names_expansion_and_damage() {
    let document = DOCUMENT.as_bytes();
    let duplicate = zip(&[("Document.xml", document), ("./document.XML", b"<x/>")]);
    let report = inspect("a.FCStd", &duplicate);
    assert_eq!(report.format_id, None);
    assert!(warns(&report, WarningCode::UnsafePath));

    for name in ["../Box.brp", "/Box.brp", "C:/Box.brp", "a\\..\\..\\Box.brp"] {
        let report = inspect("a.FCStd", &zip(&[("Document.xml", document), (name, b"x")]));
        assert!(warns(&report, WarningCode::UnsafePath), "{name}");
        assert_eq!(report.format_id, Some("native/freecad"));
    }

    let mut bomb = entry("Document.xml", document);
    bomb.declared = Some(200 << 20);
    let report = inspect("a.FCStd", &zip_entries(&[bomb]));
    assert_eq!(report.format_id, None);
    assert!(warns(&report, WarningCode::Limit));

    let mut locked = entry("Document.xml", document);
    locked.flags = 1;
    let report = inspect("a.FCStd", &zip_entries(&[locked]));
    assert_eq!(report.format_id, None);
    assert!(warns(&report, WarningCode::Encrypted));

    let few = Limits {
        archive_entries: 1,
        ..Limits::default()
    };
    let bytes = zip(&[("Document.xml", document), ("Box.brp", b"x")]);
    let report = inspect_with("a.FCStd", &bytes, &few);
    assert!(warns(&report, WarningCode::Limit));

    let mut damaged = bytes.clone();
    damaged[200] ^= 1;
    assert_eq!(inspect("a.FCStd", &damaged).format_id, None);
    for end in (0..bytes.len()).step_by(7) {
        assert_eq!(inspect("a.FCStd", &bytes[..end]).format_id, None);
    }
}
