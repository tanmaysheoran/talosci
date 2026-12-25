use super::syntax::Document;

#[cfg(test)]
mod tests;

pub(super) const UNRESOLVED: &str =
    "Unresolved Maya visibility controls were not evaluated; stored or default values were used.";

#[derive(Clone, Copy)]
pub(super) struct Visibility {
    pub shown: bool,
    pub unresolved: bool,
}

pub(super) fn inherited(document: &Document) -> Vec<Visibility> {
    let mut states: Vec<Visibility> = Vec::with_capacity(document.nodes.len());
    for (index, node) in document.nodes.iter().enumerate() {
        let mut state = local(document, index);
        if let Some(parent) = node.parent {
            let parent = states[parent];
            state.shown &= parent.shown;
            state.unresolved |= parent.unresolved;
        }
        states.push(state);
    }
    states
}

fn local(document: &Document, node: usize) -> Visibility {
    let mut unresolved = false;
    let mut shown = control(document, node, &["v", "visibility"], true, &mut unresolved);
    let source = document.input(node, &["do", "drawOverride"]);
    let layer = source.filter(|source| {
        matches!(source.attr, "di" | "drawInfo")
            && document
                .nodes
                .get(source.node)
                .is_some_and(|node| node.kind == "displayLayer")
    });
    if let Some(layer) = layer {
        if control(
            document,
            layer.node,
            &["e", "enabled"],
            true,
            &mut unresolved,
        ) {
            shown &= control(
                document,
                layer.node,
                &["v", "visibility"],
                true,
                &mut unresolved,
            );
        }
    } else {
        unresolved |= source.is_some();
        if control(
            document,
            node,
            &["ove", "overrideEnabled"],
            false,
            &mut unresolved,
        ) {
            shown &= control(
                document,
                node,
                &["ovv", "overrideVisibility"],
                true,
                &mut unresolved,
            );
        }
    }
    Visibility { shown, unresolved }
}

fn control(
    document: &Document,
    node: usize,
    aliases: &[&str],
    default: bool,
    unresolved: &mut bool,
) -> bool {
    *unresolved |= document.input(node, aliases).is_some();
    match document.nodes[node].attr(aliases) {
        None => default,
        Some(["1" | "on" | "yes" | "true"]) => true,
        Some(["0" | "off" | "no" | "false"]) => false,
        Some(_) => {
            *unresolved = true;
            default
        }
    }
}
