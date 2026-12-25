use super::UNRESOLVED;
use crate::formats::maya_scene::{scene, tests::PLANE};

fn render(extra: &str) -> Result<bool, String> {
    let value = scene(format!("{PLANE}\n{extra}").as_bytes())?;
    assert_eq!(value["geometry"]["indices"].as_array().unwrap().len(), 12);
    Ok(value["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|warning| warning == UNRESOLVED))
}

fn assert_hidden(extra: &str) {
    assert_eq!(
        render(extra),
        Err("No supported visible Maya mesh".into()),
        "{extra}"
    );
}

#[test]
fn display_layers_apply_to_shapes_transforms_and_ancestors() {
    for target in ["panelShape", "panel", "assembly"] {
        for (output, input) in [("di", "do"), ("drawInfo", "drawOverride")] {
            let link = format!("connectAttr \"layer.{output}\" \"{target}.{input}\";");
            assert_hidden(&format!(
                "createNode displayLayer -n \"layer\"; setAttr \".v\" no; {link}"
            ));
            for controls in [
                "",
                "setAttr \".v\" yes;",
                "setAttr \".e\" no; setAttr \".v\" no;",
            ] {
                let extra = format!("createNode displayLayer -n \"layer\"; {controls} {link}");
                assert_eq!(render(&extra), Ok(false), "{extra}");
            }
        }
    }
}

#[test]
fn a_visible_child_layer_does_not_reveal_a_hidden_ancestor() {
    assert_hidden(
        r#"createNode displayLayer -n "off"; setAttr ".v" no;
createNode displayLayer -n "on"; setAttr ".v" yes;
connectAttr "off.di" "assembly.do";
connectAttr "on.di" "panel.do";"#,
    );
}

#[test]
fn only_enabled_local_overrides_hide_geometry() {
    for target in ["panelShape", "panel", "assembly"] {
        for (enabled, visible) in [("ove", "ovv"), ("overrideEnabled", "overrideVisibility")] {
            let select = format!("select -ne \"{target}\";");
            assert_hidden(&format!(
                "{select} setAttr \".{enabled}\" yes; setAttr \".{visible}\" no;"
            ));
            for controls in [
                format!("setAttr \".{visible}\" no;"),
                format!("setAttr \".{enabled}\" no; setAttr \".{visible}\" no;"),
                format!("setAttr \".{enabled}\" yes; setAttr \".{visible}\" yes;"),
            ] {
                let extra = format!("{select} {controls}");
                assert_eq!(render(&extra), Ok(false), "{extra}");
            }
        }
    }
}

#[test]
fn connected_layer_values_replace_stored_local_overrides() {
    let extra = r#"select -ne "panel"; setAttr ".ove" yes; setAttr ".ovv" no;
createNode displayLayer -n "layer";
connectAttr "layer.di" "panel.do";"#;
    assert_eq!(render(extra), Ok(false));
}

#[test]
fn unresolved_controls_warn_and_use_stored_values() {
    for extra in [
        r#"connectAttr "missing:layer.di" "panel.do";"#,
        r#"createNode reference -n "other"; connectAttr "other.di" "assembly.do";"#,
        r#"createNode animCurveTU -n "curve"; connectAttr "curve.o" "panelShape.v";"#,
        r#"createNode animCurveTU -n "curve"; connectAttr "curve.o" "panelShape.ove";"#,
        r#"createNode animCurveTU -n "curve"; createNode displayLayer -n "layer";
connectAttr "curve.o" "layer.v"; connectAttr "layer.di" "panel.do";"#,
        r#"select -ne "panel"; setAttr ".v" maybe;"#,
    ] {
        assert_eq!(render(extra), Ok(true), "{extra}");
    }
    assert_hidden(
        r#"createNode animCurveTU -n "curve";
createNode displayLayer -n "layer"; setAttr ".v" no;
connectAttr "curve.o" "layer.v"; connectAttr "layer.di" "panel.do";"#,
    );
}
