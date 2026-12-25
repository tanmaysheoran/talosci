use super::iff::{
    decode_attr, parse_chunks, parse_header, sanitize_text, AttrVal, Chunk, HeaderInfo, MAX_DEPTH,
};
use super::Result;
use std::collections::HashMap;

pub(super) const NEUTRAL_COLOR: [f32; 3] = [0.65, 0.65, 0.65];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum NodeKind {
    Transform,
    Mesh,
    PolyCube,
    PolyPlane,
    PolySphere,
    PolyCylinder,
    PolyCone,
    PolyTorus,
    Shader,
    StandardSurface,
    SurfaceShader,
    ShadingEngine,
    DisplayLayer,
}

impl NodeKind {
    fn from_tag(tag: &[u8; 4]) -> Option<Self> {
        Some(match tag {
            b"XFRM" => Self::Transform,
            b"DMSH" | b"MESH" => Self::Mesh,
            b"PCUB" => Self::PolyCube,
            b"PPLN" => Self::PolyPlane,
            b"PSPH" => Self::PolySphere,
            b"PCYL" => Self::PolyCylinder,
            b"PCON" => Self::PolyCone,
            b"PTOR" => Self::PolyTorus,
            b"LAMB" | b"BLIN" | b"PHNG" => Self::Shader,
            b"STDS" => Self::StandardSurface,
            b"SRFS" => Self::SurfaceShader,
            b"SHSE" => Self::ShadingEngine,
            b"DPLY" => Self::DisplayLayer,
            _ => return None,
        })
    }

    fn is_primitive(self) -> bool {
        !matches!(
            self,
            Self::Transform
                | Self::Mesh
                | Self::Shader
                | Self::StandardSurface
                | Self::SurfaceShader
                | Self::ShadingEngine
                | Self::DisplayLayer
        )
    }
}

pub(super) struct Node<'a> {
    pub kind: NodeKind,
    pub name: String,
    pub parent_raw: Option<String>,
    pub parent_idx: Option<usize>,
    pub dag_path: String,
    pub vecs: [[f64; 3]; 5],
    pub ro: u8,
    pub visibility: bool,
    pub intermediate: bool,
    pub color: Option<[f64; 3]>,
    pub dims: [Option<f64>; 5],
    pub subs: [Option<i64>; 4],
    pub axis: Option<[f64; 3]>,
    pub geom_chunks: Vec<Chunk<'a>>,
}

impl<'a> Node<'a> {
    fn new(kind: NodeKind) -> Self {
        Self {
            kind,
            name: String::new(),
            parent_raw: None,
            parent_idx: None,
            dag_path: String::new(),
            vecs: [[0.0; 3], [0.0; 3], [1.0; 3], [0.0; 3], [0.0; 3]],
            ro: 0,
            visibility: true,
            intermediate: false,
            color: None,
            dims: [None; 5],
            subs: [None; 4],
            axis: None,
            geom_chunks: Vec::new(),
        }
    }

    fn apply_attr(&mut self, tag: &[u8; 4], body: &[u8]) -> Result<()> {
        let Some((name, val)) = decode_attr(tag, body)? else {
            return Ok(());
        };
        const SPECS: &[(&str, &str)] = &[
            ("t", "translate"),
            ("r", "rotate"),
            ("s", "scale"),
            ("rp", "rotatePivot"),
            ("sp", "scalePivot"),
        ];
        for (slot, &(short, long)) in SPECS.iter().enumerate() {
            if let Some(ch) = axis_slot(name, short, long, false) {
                if slot == 1 && ch == 3 && self.kind.is_primitive() && val.vec3().is_none() {
                    self.dims[3] = val.scalar().or(self.dims[3]);
                } else {
                    set_axis(&mut self.vecs[slot], ch, val);
                }
                return Ok(());
            }
        }
        let c_spec = match self.kind {
            NodeKind::Shader => Some(("c", "color", true)),
            NodeKind::StandardSurface => Some(("bc", "baseColor", true)),
            NodeKind::SurfaceShader => Some(("oc", "outColor", false)),
            _ => None,
        };
        if let Some(ch) = c_spec.and_then(|(s, l, r)| axis_slot(name, s, l, r)) {
            set_axis(self.color.get_or_insert([0.0; 3]), ch, val);
            return Ok(());
        }
        match name {
            "ro" | "rotateOrder" => {
                self.ro = val
                    .int()
                    .filter(|v| (0..=5).contains(v))
                    .map_or(self.ro, |v| v as u8);
            }
            "v" | "visibility" => self.visibility = val.flag().unwrap_or(self.visibility),
            "io" | "intermediateObject" => {
                self.intermediate = val.flag().unwrap_or(self.intermediate)
            }
            "w" | "width" => self.dims[0] = val.scalar().or(self.dims[0]),
            "h" | "height" => self.dims[1] = val.scalar().or(self.dims[1]),
            "d" | "depth" => self.dims[2] = val.scalar().or(self.dims[2]),
            "radius" => self.dims[3] = val.scalar().or(self.dims[3]),
            "sr" | "sectionRadius" => self.dims[4] = val.scalar().or(self.dims[4]),
            "sw" | "subdivisionsWidth" => self.subs[0] = val.int().or(self.subs[0]),
            "sh" | "subdivisionsHeight" if self.kind.is_primitive() => {
                self.subs[1] = val.int().or(self.subs[1])
            }
            "sd" | "subdivisionsDepth" => self.subs[2] = val.int().or(self.subs[2]),
            "sa" | "subdivisionsAxis" => self.subs[3] = val.int().or(self.subs[3]),
            "ax" | "axis" => self.axis = val.vec3().or(self.axis),
            _ => {}
        }
        Ok(())
    }
}

fn axis_slot(name: &str, short: &str, long: &str, is_rgb: bool) -> Option<usize> {
    if name == short || name == long {
        return Some(3);
    }
    let rest = name
        .strip_prefix(short)
        .or_else(|| name.strip_prefix(long))?;
    match (rest, is_rgb) {
        ("x" | "X", false) | ("r" | "R", true) => Some(0),
        ("y" | "Y", false) | ("g" | "G", true) => Some(1),
        ("z" | "Z", false) | ("b" | "B", true) => Some(2),
        _ => None,
    }
}

fn set_axis(dst: &mut [f64; 3], ch: usize, val: AttrVal) {
    match (ch, val) {
        (3, AttrVal::Vec3(v)) => *dst = v,
        (0..=2, v) => dst[ch] = v.scalar().unwrap_or(dst[ch]),
        _ => {}
    }
}

#[derive(Default)]
pub(super) struct Document<'a> {
    pub has_header: bool,
    pub header: HeaderInfo,
    pub nodes: Vec<Node<'a>>,
    pub conns: Vec<(String, String)>,
    pub shader_of_engine: HashMap<usize, usize>,
    pub engine_of_mesh: HashMap<usize, usize>,
    pub prim_of_mesh: HashMap<usize, usize>,
    pub layer_hidden: HashMap<usize, bool>,
}

pub(super) fn parse_document<'a>(root_body: &'a [u8], wide: bool) -> Result<Document<'a>> {
    let (mut doc, mut seen) = (Document::default(), 0usize);
    walk(root_body, wide, 0, &mut seen, &mut doc)?;
    Ok(doc)
}

fn collect_conns(
    chunk: Chunk<'_>,
    seen: &mut usize,
    conns: &mut Vec<(String, String)>,
) -> Result<()> {
    if let Some((_, sub, sw)) = chunk.is_group().then(|| chunk.group()).flatten() {
        for leaf in parse_chunks(sub, sw, seen)? {
            if matches!(&leaf.tag, b"CONN" | b"CONS") {
                conns.extend(split_pair(leaf.body, true));
            }
        }
    } else {
        conns.extend(split_pair(chunk.body, true));
    }
    Ok(())
}

fn walk<'a>(
    body: &'a [u8],
    wide: bool,
    depth: usize,
    seen: &mut usize,
    doc: &mut Document<'a>,
) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err("Maya binary nesting depth exceeded".into());
    }
    for chunk in parse_chunks(body, wide, seen)? {
        if matches!(&chunk.tag, b"CONN" | b"CONS") {
            collect_conns(chunk, seen, &mut doc.conns)?;
            continue;
        }
        let Some((kind, sub, sw)) = chunk.is_group().then(|| chunk.group()).flatten() else {
            continue;
        };
        match &kind {
            b"HEAD" => {
                doc.has_header = true;
                parse_header(sub, sw, seen, &mut doc.header)?;
            }
            b"SCRP" => doc.header.script_count += 1,
            b"CONN" | b"CONS" => collect_conns(chunk, seen, &mut doc.conns)?,
            _ => match NodeKind::from_tag(&kind) {
                Some(nk) if depth < MAX_DEPTH => {
                    let n = parse_node(nk, sub, sw, seen, doc)?;
                    doc.nodes.extend(n);
                }
                Some(_) => return Err("Maya binary nesting depth exceeded".into()),
                None => walk(sub, sw, depth + 1, seen, doc)?,
            },
        }
    }
    Ok(())
}

fn parse_node<'a>(
    kind: NodeKind,
    body: &'a [u8],
    wide: bool,
    seen: &mut usize,
    doc: &mut Document<'a>,
) -> Result<Option<Node<'a>>> {
    let mut node = Node::new(kind);
    for chunk in parse_chunks(body, wide, seen)? {
        match &chunk.tag {
            b"CREA" => {
                if let Some((n, p)) = split_pair(chunk.body, false) {
                    node.name = n;
                    node.parent_raw = (!p.is_empty()).then_some(p);
                }
            }
            b"CONN" | b"CONS" => collect_conns(chunk, seen, &mut doc.conns)?,
            b"VTBF" | b"VRTS" | b"EDGE" | b"FACE" | b"POLY" | b"PNTS" | b"CMP#" => {
                node.geom_chunks.push(chunk)
            }
            b"DBL3" | b"DBLE" | b"FLT3" | b"FLOT" | b"FLGS" | b"BOOL" | b"SHRT" | b"LONG" => {
                node.apply_attr(&chunk.tag, chunk.body)?
            }
            _ => match chunk.is_group().then(|| chunk.group()).flatten() {
                Some((k, _, _)) if &k == b"SCRP" => doc.header.script_count += 1,
                Some((k, _, _)) if matches!(&k, b"CONN" | b"CONS") => {
                    collect_conns(chunk, seen, &mut doc.conns)?
                }
                _ => {}
            },
        }
    }
    Ok((!node.name.is_empty()).then_some(node))
}

fn split_pair(body: &[u8], need_second: bool) -> Option<(String, String)> {
    let mut parts = body.get(1..)?.split(|&b| b == 0);
    let first = sanitize_text(parts.next()?, 512);
    let second = parts
        .next()
        .map(|s| sanitize_text(s, 512))
        .unwrap_or_default();
    (!first.is_empty() && (!need_second || !second.is_empty())).then_some((first, second))
}

pub(super) fn resolve_connections(doc: &mut Document<'_>) {
    let (mut by_dag, mut by_name) = (HashMap::new(), HashMap::new());
    for (i, n) in doc.nodes.iter().enumerate() {
        by_dag.entry(n.dag_path.as_str()).or_insert(i);
        by_name.entry(n.name.as_str()).or_insert(i);
    }
    let find = |raw: &str| {
        let t = raw.trim();
        let rooted = format!("|{}", t.trim_start_matches('|'));
        let leaf = t.rsplit('|').next().unwrap_or(t);
        by_dag
            .get(rooted.as_str())
            .or_else(|| by_name.get(leaf))
            .copied()
    };
    use NodeKind::{DisplayLayer, Mesh, Shader, ShadingEngine, StandardSurface, SurfaceShader};
    for (sp, dp) in &doc.conns {
        let (Some((sn, sa)), Some((dn, da))) = (sp.split_once('.'), dp.split_once('.')) else {
            continue;
        };
        let (Some(s), Some(d)) = (find(sn), find(dn)) else {
            continue;
        };
        let (sk, dk) = (doc.nodes[s].kind, doc.nodes[d].kind);
        match (
            sa.split(['.', '[']).next().unwrap_or(sa),
            da.split(['.', '[']).next().unwrap_or(da),
        ) {
            ("oc" | "outColor", "ss" | "surfaceShader")
                if matches!(sk, Shader | StandardSurface | SurfaceShader)
                    && dk == ShadingEngine =>
            {
                doc.shader_of_engine.insert(d, s);
            }
            ("iog" | "instObjGroups", "dsm" | "dagSetMembers")
                if sk == Mesh && dk == ShadingEngine =>
            {
                doc.engine_of_mesh.insert(s, d);
            }
            ("out" | "output" | "outMesh", "i" | "inMesh") if sk.is_primitive() && dk == Mesh => {
                doc.prim_of_mesh.insert(d, s);
            }
            ("di" | "drawInfo", "do" | "drawOverride")
                if sk == DisplayLayer && !doc.nodes[s].visibility =>
            {
                doc.layer_hidden.insert(d, true);
            }
            _ => {}
        }
    }
}
