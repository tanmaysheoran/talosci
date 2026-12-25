use super::*;

fn cwfl(source: &str, destination: &str) -> Vec<u8> {
    let mut body = vec![0];
    body.extend_from_slice(source.as_bytes());
    body.push(0);
    body.extend_from_slice(destination.as_bytes());
    body.push(0);
    chunk(b"CWFL", &body, true)
}

#[test]
fn nested_cons_cwfl_links_emit_the_stored_poly_cube_dimensions() {
    let cube = [
        crea("polyCube1", None, true),
        attr(b"DBLE", "w", &2.0f64.to_be_bytes(), true),
        attr(b"DBLE", "h", &3.0f64.to_be_bytes(), true),
        attr(b"DBLE", "d", &4.0f64.to_be_bytes(), true),
    ];
    let shape = group(b"DMSH", &[crea("cubeShape", None, true)], true);
    let connection = group(b"CONN", &[cwfl("polyCube1.out", "cubeShape.i")], true);
    let mut list_body = b"CONS".to_vec();
    list_body.extend_from_slice(&connection);
    let list = chunk(b"LIS8", &list_body, true);
    let root = [
        head("2024", "cm", "deg", true),
        group(b"PCUB", &cube, true),
        shape,
        list,
    ];
    let value = scene(&group(b"Maya", &root, true)).unwrap();
    assert_eq!(value["objects"][0]["triangle_count"], 12);

    let positions = value["geometry"]["positions"].as_array().unwrap();
    for (axis, expected) in [(0, 1.0), (1, 1.5), (2, 2.0)] {
        let values = positions
            .iter()
            .skip(axis)
            .step_by(3)
            .map(|value| value.as_f64().unwrap());
        let (min, max) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), value| {
            (min.min(value), max.max(value))
        });
        assert!((min + expected).abs() < 1e-6);
        assert!((max - expected).abs() < 1e-6);
    }
}

#[test]
fn procedural_cube_plane_shading_visibility_and_script_warning() {
    let f = false;
    let bc: Vec<u8> = [0.25f32, 0.5, 0.0]
        .iter()
        .flat_map(|c| c.to_be_bytes())
        .collect();
    let cube = [
        crea("polyCube1", None, f),
        attr(b"DBLE", "w", &2.0f64.to_be_bytes(), f),
        attr(b"DBLE", "h", &3.0f64.to_be_bytes(), f),
        attr(b"DBLE", "d", &4.0f64.to_be_bytes(), f),
    ];
    let plane = [
        crea("polyPlane1", None, f),
        attr(b"LONG", "sw", &2i32.to_be_bytes(), f),
        attr(b"LONG", "sh", &3i32.to_be_bytes(), f),
    ];
    let kids = [
        head("2024", "mm", "deg", f),
        group(b"PCUB", &cube, f),
        group(b"PPLN", &plane, f),
        group(b"DMSH", &[crea("cubeShape", None, f)], f),
        group(b"DMSH", &[crea("planeShape", None, f)], f),
        group(
            b"DMSH",
            &[crea("origShape", None, f), attr(b"BOOL", "io", &[1], f)],
            f,
        ),
        group(
            b"XFRM",
            &[crea("hGrp", None, f), attr(b"BOOL", "v", &[0], f)],
            f,
        ),
        group(b"DMSH", &[crea("hShape", Some("hGrp"), f)], f),
        group(
            b"DPLY",
            &[crea("layer1", None, f), attr(b"BOOL", "v", &[0], f)],
            f,
        ),
        group(b"DMSH", &[crea("layerShape", None, f)], f),
        group(
            b"STDS",
            &[crea("aiMat", None, f), attr(b"FLT3", "bc", &bc, f)],
            f,
        ),
        group(b"SHSE", &[crea("aiSG", None, f)], f),
        group(b"SCRP", &[crea("badScript", None, f)], f),
        cons("polyCube1.outMesh", "cubeShape.inMesh", f),
        cons("polyPlane1.out", "planeShape.inMesh", f),
        cons("aiMat.outColor", "aiSG.surfaceShader", f),
        cons("cubeShape.iog", "aiSG.dsm", f),
        cons("layer1.drawInfo", "layerShape.drawOverride", f),
    ];
    let val = scene(&group(b"Maya", &kids, f)).unwrap();
    let objs = val["objects"].as_array().unwrap();
    assert_eq!((val["units"].as_str(), objs.len()), (Some("mm"), 2));
    assert_eq!(
        (&objs[0]["triangle_count"], &objs[0]["material"]),
        (&12.into(), &"aiMat".into())
    );
    assert_eq!(objs[1]["triangle_count"], 12);
    let vc = val["geometry"]["vertex_colors"].as_array().unwrap();
    assert!((vc[0].as_f64().unwrap() - 0.537_098_7).abs() < 1e-4);
    assert!((vc[1].as_f64().unwrap() - 0.735_356_9).abs() < 1e-4);
    assert!(val["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w.as_str().unwrap().contains("inert")));
}
