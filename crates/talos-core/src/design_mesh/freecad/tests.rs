use serde_json::Value;

use super::bms::parse_bms;
use super::brep::parse_brep;
use super::scene;
use crate::formats::container::compression::crc32;

fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut cd) = (Vec::new(), Vec::new());
    let u16le = |b: &mut Vec<u8>, v: u16| b.extend_from_slice(&v.to_le_bytes());
    let u32le = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
    for &(name, data) in entries {
        let (off, sum, len, nlen) = (
            out.len() as u32,
            crc32(data),
            data.len() as u32,
            name.len() as u16,
        );
        out.extend_from_slice(b"PK\x03\x04");
        for v in [20, 0, 0] {
            u16le(&mut out, v);
        }
        for v in [0, sum, len, len] {
            u32le(&mut out, v);
        }
        for v in [nlen, 0] {
            u16le(&mut out, v);
        }
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        cd.extend_from_slice(b"PK\x01\x02");
        for v in [20, 20, 0, 0] {
            u16le(&mut cd, v);
        }
        for v in [0, sum, len, len] {
            u32le(&mut cd, v);
        }
        for v in [nlen, 0, 0, 0, 0] {
            u16le(&mut cd, v);
        }
        for v in [0, off] {
            u32le(&mut cd, v);
        }
        cd.extend_from_slice(name.as_bytes());
    }
    let (cd_off, cd_len, count) = (out.len() as u32, cd.len() as u32, entries.len() as u16);
    out.extend_from_slice(&cd);
    out.extend_from_slice(b"PK\x05\x06");
    u32le(&mut out, 0);
    for v in [count, count] {
        u16le(&mut out, v);
    }
    for v in [cd_len, cd_off] {
        u32le(&mut out, v);
    }
    u16le(&mut out, 0);
    out
}

fn color_list(rgba: &[u32]) -> Vec<u8> {
    let mut out = (rgba.len() as u32).to_le_bytes().to_vec();
    for c in rgba {
        out.extend_from_slice(&c.to_le_bytes());
    }
    out
}

fn bms_bytes(versioned: bool, tail: bool, pts: &[[f32; 3]], tris: &[[u32; 3]]) -> Vec<u8> {
    let mut out = Vec::new();
    if versioned {
        out.extend_from_slice(&1u32.to_le_bytes());
    }
    out.extend_from_slice(&(pts.len() as u32).to_le_bytes());
    out.extend_from_slice(&(tris.len() as u32).to_le_bytes());
    for p in pts {
        for c in p {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    for t in tris {
        for &i in t {
            out.extend_from_slice(&i.to_le_bytes());
        }
        out.extend_from_slice(&[0u8; 12]);
    }
    if tail {
        out.extend_from_slice(&[0u8; 24]);
    }
    out
}

fn arr3(v: &Value, key: &str, idx: usize) -> [f64; 3] {
    let a = v["geometry"][key].as_array().unwrap();
    [
        a[idx * 3].as_f64().unwrap(),
        a[idx * 3 + 1].as_f64().unwrap(),
        a[idx * 3 + 2].as_f64().unwrap(),
    ]
}

fn tri(v: &Value, idx: usize) -> [u64; 3] {
    let i = v["geometry"]["indices"].as_array().unwrap();
    [
        i[idx * 3].as_u64().unwrap(),
        i[idx * 3 + 1].as_u64().unwrap(),
        i[idx * 3 + 2].as_u64().unwrap(),
    ]
}

const BREP_V1: &str = "\
DBRep_DrawableShape
CASCADE Topology V1, (c) Matra-Datavision
Locations 1
1 1 0 0 10 0 1 0 0 0 0 1 0
Curve2ds 0
Curves 0
Polygon3D 0
PolygonOnTriangulations 0
Surfaces 1
1 0 0 0 0 0 1 1 0 0
Triangulations 1
3 1 0
0.1
0 0 0 2 0 0 0 2 0
1 2 3
TShapes 2
Fa 1 1e-07 1 0 2 1 0101100 *
Sh 0101100 +2 0 *
+1 1
";

const BREP_V3_TWO_FACE: &str = "\
DBRep_DrawableShape
CASCADE Topology V3, (c) Open Cascade
Locations 3
1 1 0 0 5 0 1 0 0 0 0 1 0
1 1 0 0 0 0 1 0 3 0 0 1 0
2 1 1 2 -1 0
Curve2ds 0
Curves 0
Surfaces 0
Triangulations 2
3 1 1 1
0.05
0 0 0 1 0 0 0 1 0
0 0 1 0 0 1
1 2 3
0 0 1 0 0 1 0 0 1
3 1 0 1
0.05
0 0 1 1 0 1 0 1 1
1 2 3
0 0 1 0 0 1 0 0 1
TShapes 3
Fa 1 1e-07 0 0 2 1 0101100 *
Fa 1 1e-07 0 0 2 2 0101100 *
Co 0101100 +3 3 -2 0 *
+1 0
";

const BREP_EMPTY_TRI: &str = "CASCADE Topology V1\nLocations 0\nTriangulations 0\nTShapes 0\n";

#[test]
fn brep_v1_and_v3_locations_winding_and_colors() {
    let diffuse = color_list(&[0xff00_00ff, 0x00ff_00ff]);
    let doc = r#"<?xml version='1.0' encoding='utf-8'?>
<Document SchemaVersion="4" ProgramVersion="0.21.2">
  <Objects><Object type="Part::Feature" name="V1Part" id="1"/><Object type="Part::Feature" name="V3Part" id="2"/></Objects>
  <ObjectData>
    <Object name="V1Part"><Properties>
      <Property name="Label"><String value="Bracket"/></Property>
      <Property name="Shape"><Part file="v1.brp"/></Property>
      <Property name="Placement"><PropertyPlacement Px="10" Py="0" Pz="0" Q0="0" Q1="0" Q2="0" Q3="1"/></Property>
    </Properties></Object>
    <Object name="V3Part"><Properties><Property name="Shape"><Part file="v3.brp"/></Property></Properties></Object>
  </ObjectData>
</Document>"#;
    let gui = r#"<Document><ViewProviderData>
  <ViewProvider name="V1Part"><Properties>
    <Property name="Visibility"><Bool value="true"/></Property>
    <Property name="ShapeColor"><PropertyColor value="4261478399"/></Property>
  </Properties></ViewProvider>
  <ViewProvider name="V3Part"><Properties><Property name="DiffuseColor"><ColorList file="DiffuseColor"/></Property></Properties></ViewProvider>
</ViewProviderData></Document>"#;
    let s = scene(&zip(&[
        ("Document.xml", doc.as_bytes()),
        ("GuiDocument.xml", gui.as_bytes()),
        ("v1.brp", BREP_V1.as_bytes()),
        ("v3.brp", BREP_V3_TWO_FACE.as_bytes()),
        ("DiffuseColor", &diffuse),
    ]))
    .unwrap();
    assert_eq!(
        (s["units"].as_str(), s["up_axis"].as_str()),
        (Some("mm"), Some("z"))
    );
    assert_eq!(s["objects"].as_array().unwrap().len(), 2);
    assert!((arr3(&s, "positions", 0)[0] - 10.0).abs() < 1e-6);
    assert_eq!(tri(&s, 0), [0, 1, 2]);
    assert!((arr3(&s, "vertex_colors", 0)[0] - 254.0 / 255.0).abs() < 1e-4);
    assert!((arr3(&s, "positions", 3)[0] - 5.0).abs() < 1e-6);
    assert!((arr3(&s, "positions", 3)[1] + 3.0).abs() < 1e-6);
    assert_eq!(tri(&s, 1), [3, 4, 5]);
    assert!((arr3(&s, "vertex_colors", 3)[0] - 1.0).abs() < 1e-4);
    assert_eq!(tri(&s, 2), [6, 8, 7]);
    assert!((arr3(&s, "vertex_colors", 6)[1] - 1.0).abs() < 1e-4);
}

#[test]
fn body_visibility_and_link_transform_with_scale() {
    let q = std::f64::consts::FRAC_1_SQRT_2;
    let doc = format!(
        r#"<Document SchemaVersion="4">
  <Objects>
    <Object type="PartDesign::Body" name="Body"/><Object type="PartDesign::Pad" name="Pad"/>
    <Object type="PartDesign::Body" name="TipBody"/><Object type="PartDesign::Pad" name="TipPad"/>
    <Object type="App::Link" name="LinkA"/><Object type="App::Link" name="Mirror"/>
  </Objects>
  <ObjectData>
    <Object name="Body"><Properties><Property name="Shape"><Part file="v1.brp"/></Property><Property name="Tip"><Link value="Pad"/></Property><Property name="Group"><LinkList><Link value="Pad"/></LinkList></Property></Properties></Object>
    <Object name="Pad"><Properties><Property name="Shape"><Part file="v1.brp"/></Property></Properties></Object>
    <Object name="TipBody"><Properties><Property name="Tip"><Link value="TipPad"/></Property></Properties></Object>
    <Object name="TipPad"><Properties><Property name="Shape"><Part file="v1.brp"/></Property></Properties></Object>
    <Object name="LinkA"><Properties>
      <Property name="LinkedObject"><Link value="Body"/></Property>
      <Property name="Scale"><Float value="2"/></Property>
      <Property name="ScaleVector"><PropertyVector valueX="1" valueY="2" valueZ="1"/></Property>
      <Property name="Placement"><PropertyPlacement Px="0" Py="0" Pz="5" Q0="0" Q1="0" Q2="{q}" Q3="{q}"/></Property>
    </Properties></Object>
    <Object name="Mirror"><Properties>
      <Property name="LinkedObject"><Link value="Body"/></Property>
      <Property name="ScaleVector"><PropertyVector valueX="-1" valueY="1" valueZ="1"/></Property>
    </Properties></Object>
  </ObjectData>
</Document>"#
    );
    let gui = r#"<Document><ViewProviderData>
  <ViewProvider name="Pad"><Properties><Property name="Visibility"><Bool value="false"/></Property></Properties></ViewProvider>
  <ViewProvider name="TipPad"><Properties><Property name="Visibility"><Bool value="false"/></Property></Properties></ViewProvider>
</ViewProviderData></Document>"#;
    let s = scene(&zip(&[
        ("Document.xml", doc.as_bytes()),
        ("GuiDocument.xml", gui.as_bytes()),
        ("v1.brp", BREP_V1.as_bytes()),
    ]))
    .unwrap();
    let objs = s["objects"].as_array().unwrap();
    assert_eq!(objs.len(), 4);
    assert_eq!(
        (
            objs[0]["id"].as_str(),
            objs[1]["id"].as_str(),
            objs[2]["id"].as_str()
        ),
        (Some("Body"), Some("TipBody::TipPad"), Some("LinkA::Body"))
    );
    let lp = arr3(&s, "positions", 6);
    assert!(lp[0].abs() < 1e-6 && (lp[1] - 20.0).abs() < 1e-6 && (lp[2] - 5.0).abs() < 1e-6);
    assert_eq!(tri(&s, 3), [9, 11, 10]);
}

#[test]
fn bms_and_parametric_fallbacks_plus_warnings() {
    let pts = [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let mesh8 = bms_bytes(false, false, &pts, &[[0, 1, 2]]);
    let mesh12 = bms_bytes(true, true, &pts, &[[0, 1, 2]]);
    assert_eq!(parse_bms(&mesh12).unwrap().triangles.len(), 1);
    let doc = r#"<Document SchemaVersion="4">
  <Objects>
    <Object type="Mesh::Feature" name="M1"/><Object type="Part::Box" name="Box1"/>
    <Object type="Part::Cylinder" name="Cyl1"/><Object type="Part::Sphere" name="Sph1"/>
    <Object type="Part::FeaturePython" name="Scripted"/><Object type="App::Link" name="Ext"/>
  </Objects>
  <ObjectData>
    <Object name="M1"><Properties><Property name="Mesh"><Mesh file="MeshKernel.bms"/></Property><Property name="Placement"><PropertyPlacement Px="3" Py="4" Pz="0" Q0="0" Q1="0" Q2="0" Q3="1"/></Property></Properties></Object>
    <Object name="Box1"><Properties><Property name="Shape"><Part file="empty.brp"/></Property><Property name="Length"><Float value="4"/></Property><Property name="Width"><Float value="5"/></Property><Property name="Height"><Float value="6"/></Property></Properties></Object>
    <Object name="Cyl1"><Properties><Property name="Radius"><Float value="2"/></Property><Property name="Height"><Float value="8"/></Property></Properties></Object>
    <Object name="Sph1"><Properties><Property name="Radius"><Float value="3"/></Property><Property name="Angle3"><Float value="180"/></Property></Properties></Object>
    <Object name="Scripted"><Properties><Property name="Proxy" type="App::PropertyPythonObject"><Python value="evil()"/></Property></Properties></Object>
    <Object name="Ext"><Properties><Property name="LinkedObject"><XLink file="other.FCStd" name="Part"/></Property></Properties></Object>
  </ObjectData>
</Document>"#;
    let s = scene(&zip(&[
        ("Document.xml", doc.as_bytes()),
        ("MeshKernel.bms", &mesh8),
        ("empty.brp", BREP_EMPTY_TRI.as_bytes()),
    ]))
    .unwrap();
    assert_eq!(s["objects"].as_array().unwrap().len(), 4);
    assert!(
        (arr3(&s, "positions", 0)[0] - 3.0).abs() < 1e-6
            && (arr3(&s, "positions", 0)[1] - 4.0).abs() < 1e-6
    );
    let warns = s["warnings"].as_array().unwrap();
    for needle in ["scripted", "External", "partial revolution"] {
        assert!(
            warns.iter().any(|w| w.as_str().unwrap().contains(needle)),
            "missing warning: {needle}"
        );
    }
}

#[test]
fn rejects_corrupt_traversal_cyclic_and_empty_inputs() {
    let empty_doc = r#"<Document SchemaVersion="4"><Objects/><ObjectData/></Document>"#;
    assert!(scene(&zip(&[("Document.xml", empty_doc.as_bytes())]))
        .unwrap_err()
        .starts_with("no_3d_geometry:"));
    let trav = r#"<Document SchemaVersion="4"><Objects><Object type="Part::Feature" name="A"/></Objects><ObjectData><Object name="A"><Properties><Property name="Shape"><Part file="../evil.brp"/></Property></Properties></Object></ObjectData></Document>"#;
    assert!(scene(&zip(&[
        ("Document.xml", trav.as_bytes()),
        ("../evil.brp", BREP_V1.as_bytes())
    ]))
    .unwrap_err()
    .starts_with("no_3d_geometry:"));
    let missing = r#"<Document SchemaVersion="4"><Objects><Object type="Part::Feature" name="A"/></Objects><ObjectData><Object name="A"><Properties><Property name="Shape"><Part file="missing.brp"/></Property></Properties></Object></ObjectData></Document>"#;
    assert!(scene(&zip(&[("Document.xml", missing.as_bytes())]))
        .unwrap_err()
        .starts_with("no_3d_geometry:"));
    assert!(parse_bms(&bms_bytes(false, false, &[[0.0, 0.0, 0.0]], &[[0, 1, 2]])).is_err());
    assert!(parse_bms(&[1, 2, 3]).is_err());
    assert!(parse_bms(&bms_bytes(
        false,
        false,
        &[[f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        &[[0, 1, 2]]
    ))
    .is_err());
    assert!(
        parse_brep("CASCADE Topology V1\nLocations 1\n2 1 1 0\nTriangulations 0\nTShapes 0\n")
            .is_err()
    );
    let orphan = parse_brep("CASCADE Topology V1\nLocations 0\nTriangulations 1\n3 1 0\n0.1\n0 0 0 1 0 0 0 1 0\n1 2 3\nTShapes 0\n").unwrap();
    assert!(orphan.fallback_used && orphan.faces.len() == 1);
}
