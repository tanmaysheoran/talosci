use super::iff::{parse_chunks, sanitize_text, Chunk, MAX_DEPTH};
use super::nodes::{Document, NodeKind};
use super::Result;
use std::collections::HashMap;

pub(super) fn collect(
    chunk: Chunk<'_>,
    seen: &mut usize,
    conns: &mut Vec<(String, String)>,
) -> Result<()> {
    if let Some((kind, body, wide)) = chunk.is_group().then(|| chunk.group()).flatten() {
        if matches!(&kind, b"CONN" | b"CONS") {
            collect_records(body, wide, 0, seen, conns)?;
        }
    } else if matches!(&chunk.tag, b"CWFL" | b"CONN" | b"CONS") {
        conns.extend(split_pair(chunk.body, true));
    }
    Ok(())
}

fn collect_records(
    body: &[u8],
    wide: bool,
    depth: usize,
    seen: &mut usize,
    conns: &mut Vec<(String, String)>,
) -> Result<()> {
    if depth >= MAX_DEPTH {
        return Err("Maya connection group nesting depth exceeded".into());
    }
    for chunk in parse_chunks(body, wide, seen)? {
        if matches!(&chunk.tag, b"CWFL" | b"CONN" | b"CONS") {
            conns.extend(split_pair(chunk.body, true));
        } else if let Some((kind, sub, sub_wide)) =
            chunk.is_group().then(|| chunk.group()).flatten()
        {
            if matches!(&kind, b"CONN" | b"CONS") {
                collect_records(sub, sub_wide, depth + 1, seen, conns)?;
            }
        }
    }
    Ok(())
}

pub(super) fn split_pair(body: &[u8], need_second: bool) -> Option<(String, String)> {
    let mut parts = body.get(1..)?.split(|&byte| byte == 0);
    let first = sanitize_text(parts.next()?, 512);
    let second = parts
        .next()
        .map(|part| sanitize_text(part, 512))
        .unwrap_or_default();
    (!first.is_empty() && (!need_second || !second.is_empty())).then_some((first, second))
}

pub(super) fn resolve(doc: &mut Document<'_>) {
    let (mut by_dag, mut by_name) = (HashMap::new(), HashMap::new());
    for (index, node) in doc.nodes.iter().enumerate() {
        by_dag.entry(node.dag_path.as_str()).or_insert(index);
        by_name.entry(node.name.as_str()).or_insert(index);
    }
    let find = |raw: &str| {
        let trimmed = raw.trim();
        let rooted = format!("|{}", trimmed.trim_start_matches('|'));
        let leaf = trimmed.rsplit('|').next().unwrap_or(trimmed);
        by_dag
            .get(rooted.as_str())
            .or_else(|| by_name.get(leaf))
            .copied()
    };
    use NodeKind::{DisplayLayer, Mesh, Shader, ShadingEngine, StandardSurface, SurfaceShader};
    for (source, destination) in &doc.conns {
        let (Some((source_node, source_attr)), Some((dest_node, dest_attr))) =
            (source.split_once('.'), destination.split_once('.'))
        else {
            continue;
        };
        if matches!(
            dest_attr.split(['.', '[']).next().unwrap_or(dest_attr),
            "i" | "inMesh" | "pt" | "pnts" | "twl"
        ) {
            let leaf = dest_node.rsplit('|').next().unwrap_or(dest_node);
            doc.cached_input_blocked.insert(leaf.to_owned());
        }
        let (Some(source), Some(destination)) = (find(source_node), find(dest_node)) else {
            continue;
        };
        let (source_kind, dest_kind) = (doc.nodes[source].kind, doc.nodes[destination].kind);
        match (
            source_attr.split(['.', '[']).next().unwrap_or(source_attr),
            dest_attr.split(['.', '[']).next().unwrap_or(dest_attr),
        ) {
            ("oc" | "outColor", "ss" | "surfaceShader")
                if matches!(source_kind, Shader | StandardSurface | SurfaceShader)
                    && dest_kind == ShadingEngine =>
            {
                doc.shader_of_engine.insert(destination, source);
            }
            ("iog" | "instObjGroups", "dsm" | "dagSetMembers")
                if source_kind == Mesh && dest_kind == ShadingEngine =>
            {
                doc.engine_of_mesh.insert(source, destination);
            }
            ("out" | "output" | "outMesh", "i" | "inMesh")
                if source_kind.is_primitive() && dest_kind == Mesh =>
            {
                doc.prim_of_mesh.insert(destination, source);
            }
            ("di" | "drawInfo", "do" | "drawOverride")
                if source_kind == DisplayLayer && !doc.nodes[source].visibility =>
            {
                doc.layer_hidden.insert(destination, true);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::collect_records;

    fn record(tag: &[u8; 4], source: &str, destination: &str, wide: bool) -> Vec<u8> {
        let mut body = vec![0];
        body.extend_from_slice(source.as_bytes());
        body.push(0);
        body.extend_from_slice(destination.as_bytes());
        body.push(0);
        let mut bytes = tag.to_vec();
        if wide {
            bytes.extend_from_slice(&[0; 4]);
            bytes.extend_from_slice(&(body.len() as u64).to_be_bytes());
        } else {
            bytes.extend_from_slice(&(body.len() as u32).to_be_bytes());
        }
        bytes.extend_from_slice(&body);
        let unit = if wide { 8 } else { 4 };
        bytes.resize(bytes.len().next_multiple_of(unit), 0);
        bytes
    }

    #[test]
    fn connection_groups_keep_cwfl_and_legacy_leaf_records() {
        for wide in [false, true] {
            let mut body = Vec::new();
            body.extend(record(b"CWFL", "source.a", "target.a", wide));
            body.extend(record(b"CONN", "source.b", "target.b", wide));
            body.extend(record(b"CONS", "source.c", "target.c", wide));
            let mut seen = 0;
            let mut conns = Vec::new();
            collect_records(&body, wide, 0, &mut seen, &mut conns).unwrap();
            assert_eq!(
                conns,
                [
                    ("source.a".into(), "target.a".into()),
                    ("source.b".into(), "target.b".into()),
                    ("source.c".into(), "target.c".into()),
                ]
            );
        }
    }
}
