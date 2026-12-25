use super::scene;

#[test]
fn plane_defaults_are_one_centimeter_in_document_units() {
    for (unit, expected) in [("mm", 10.), ("m", 0.01), ("in", 1. / 2.54)] {
        let source = format!(
            r#"//Maya ASCII 2024 scene
currentUnit -l {unit};
createNode transform -n "panel";
createNode mesh -n "panelShape" -p "panel";
createNode polyPlane -n "generator";
    setAttr ".h" 7;
connectAttr "generator.out" "panelShape.i";
"#
        );
        let value = scene(source.as_bytes()).unwrap();
        let geometry = &value["geometry"];
        assert_eq!(geometry["indices"].as_array().unwrap().len(), 10 * 10 * 6);
        let extent = |axis: usize| {
            geometry["positions"]
                .as_array()
                .unwrap()
                .chunks_exact(3)
                .map(|point| point[axis].as_f64().unwrap().abs())
                .fold(0.0_f64, f64::max)
                * 2.
        };
        assert!((extent(0) - expected).abs() < 1e-6);
        assert_eq!(extent(2), 7.);
    }
}
