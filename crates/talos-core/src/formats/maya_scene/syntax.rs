use std::collections::HashMap;

use super::lexer::{connection, flag, value, Lexer};

const MAX_WORDS: usize = 2_000_000;
const MAX_RECORDS: usize = 100_000;
const MAX_NODES: usize = 10_000;
const MAX_NODE_RECORDS: usize = 1024;
pub(super) const DEFAULT_GROUP: &str = "initialShadingGroup";

pub(super) struct Node<'a> {
    pub kind: &'a str,
    pub name: &'a str,
    pub path: String,
    pub uid: Option<&'a str>,
    pub parent: Option<usize>,
    pub attrs: Vec<(&'a str, Vec<&'a str>)>,
    pub sizes: Vec<(&'a str, usize)>,
}

impl<'a> Node<'a> {
    pub fn attr(&self, names: &[&str]) -> Option<&[&'a str]> {
        self.attrs
            .iter()
            .rev()
            .find(|(key, _)| names.contains(key))
            .map(|(_, values)| values.as_slice())
    }
}

#[derive(Clone, Copy)]
pub(super) struct Plug<'a> {
    pub node: usize,
    pub attr: &'a str,
}

#[derive(Default)]
pub(super) struct Document<'a> {
    pub nodes: Vec<Node<'a>>,
    pub incoming: Vec<Vec<(Plug<'a>, &'a str)>>,
    pub outgoing: Vec<Vec<(&'a str, Plug<'a>)>>,
    pub units: Option<String>,
    pub radians: bool,
    pub color_space: Option<&'a str>,
    pub inert: bool,
    pub textures: bool,
    names: HashMap<String, Option<usize>>,
    current: Option<usize>,
    default_colors_selected: bool,
}

impl<'a> Document<'a> {
    pub fn read(text: &'a str) -> Result<Self, String> {
        let mut document = Self::default();
        let mut links = Vec::new();
        let mut lexer = Lexer { rest: text };
        let mut words = Vec::new();
        let mut records = 0;
        let mut total = 0;
        while let Some(word) = lexer.word()? {
            total += 1;
            if total > MAX_WORDS || records > MAX_RECORDS {
                return Err("Maya scene record budget exceeded".into());
            }
            if word != ";" {
                words.push(word);
                continue;
            }
            records += 1;
            match words.as_slice() {
                ["createNode", kind, flags @ ..] => {
                    let name = flag(flags, "-n", "-name").ok_or("Maya node has no name")?;
                    let parent = flag(flags, "-p", "-parent")
                        .map(|name| document.node(name).ok_or("unresolved Maya DAG parent"))
                        .transpose()?;
                    document.current = Some(document.add(kind, name, parent)?);
                }
                ["setAttr", args @ ..] => document.set_attr(args)?,
                ["select", args @ ..] => {
                    document.default_colors_selected = args.last().is_some_and(|name| {
                        matches!(
                            value(name),
                            ":defaultColorMgtGlobals" | "defaultColorMgtGlobals"
                        )
                    });
                    document.current = args
                        .last()
                        .filter(|name| !name.starts_with('-'))
                        .and_then(|name| document.node(value(name)));
                }
                ["connectAttr", args @ ..] => links.push(connection(args)?),
                ["disconnectAttr", ..] => {
                    return Err("Maya scene has unsupported connection edits".into())
                }
                ["currentUnit", args @ ..] => {
                    if let Some(unit) = flag(args, "-l", "-linear") {
                        document.units = super::length_unit(unit);
                        if document.units.is_none() {
                            return Err("unsupported Maya linear unit".into());
                        }
                    }
                    if let Some(unit) = flag(args, "-a", "-angle") {
                        document.radians = match unit {
                            "rad" | "radian" => true,
                            "deg" | "degree" => false,
                            _ => return Err("unsupported Maya angle unit".into()),
                        };
                    }
                }
                ["file" | "eval" | "source", ..] => document.inert = true,
                ["rename", "-uid", uid] => {
                    if let Some(node) = document.current {
                        document.nodes[node].uid = maya_uid(value(uid));
                    }
                }
                ["parent" | "delete", ..] | ["rename", _, _, ..]
                    if !matches!(words.get(1), Some(&"-uid")) =>
                {
                    return Err("Maya scene has unsupported DAG edits".into());
                }
                _ => {}
            }
            words.clear();
        }
        if !words.is_empty() {
            return Err("incomplete Maya statement".into());
        }
        let default_group = document.default_group(&links)?;
        document
            .incoming
            .resize_with(document.nodes.len(), Vec::new);
        document
            .outgoing
            .resize_with(document.nodes.len(), Vec::new);
        for (from, to) in links {
            let Some(to) = document.plug(to) else {
                continue;
            };
            let from = document
                .plug(from)
                .filter(|from| Some(from.node) != default_group)
                .unwrap_or(Plug {
                    node: usize::MAX,
                    attr: "",
                });
            let default_member =
                Some(to.node) == default_group && !matches!(to.attr, "ss" | "surfaceShader");
            if (!default_member && document.incoming[to.node].len() == MAX_NODE_RECORDS)
                || (from.node != usize::MAX
                    && document.outgoing[from.node].len() == MAX_NODE_RECORDS)
            {
                return Err("Maya node connection budget exceeded".into());
            }
            if !default_member {
                document.incoming[to.node].push((from, to.attr));
            }
            if from.node != usize::MAX {
                document.outgoing[from.node].push((from.attr, to));
            }
        }
        Ok(document)
    }

    fn default_group(&mut self, links: &[(&str, &str)]) -> Result<Option<usize>, String> {
        let linked = links.iter().any(|(_, to)| {
            to.split_once('.')
                .is_some_and(|(name, _)| name.trim_start_matches(':') == DEFAULT_GROUP)
        });
        if !linked || self.names.contains_key(DEFAULT_GROUP) {
            return Ok(None);
        }
        self.add("shadingEngine", DEFAULT_GROUP, None).map(Some)
    }

    fn add(
        &mut self,
        kind: &'a str,
        name: &'a str,
        parent: Option<usize>,
    ) -> Result<usize, String> {
        if self.nodes.len() == MAX_NODES || name.len() > 256 || kind.len() > 128 {
            return Err("Maya node budget exceeded".into());
        }
        if name.is_empty() || name.contains(['\\', '|', '.', '"']) {
            return Err("invalid Maya node name".into());
        }
        let prefix = parent.map(|parent| self.nodes[parent].path.as_str());
        let path = format!("{}|{name}", prefix.unwrap_or_default());
        if path.len() > 1024 || self.names.contains_key(&path) {
            return Err("invalid or duplicate Maya DAG path".into());
        }
        let index = self.nodes.len();
        self.names.insert(path.clone(), Some(index));
        self.names
            .entry(name.trim_start_matches(':').into())
            .and_modify(|existing| *existing = None)
            .or_insert(Some(index));
        self.nodes.push(Node {
            kind,
            name,
            path,
            uid: None,
            parent,
            attrs: Vec::new(),
            sizes: Vec::new(),
        });
        self.default_colors_selected = false;
        self.inert |= kind == "script";
        self.textures |= kind == "file";
        Ok(index)
    }

    fn node(&self, name: &str) -> Option<usize> {
        let name = name.trim_start_matches(':');
        self.names.get(name).copied().flatten().or_else(|| {
            (!name.starts_with('|') && name.contains('|'))
                .then(|| self.names.get(&format!("|{name}")).copied().flatten())
                .flatten()
        })
    }

    fn plug(&self, plug: &'a str) -> Option<Plug<'a>> {
        let (name, attr) = plug.split_once('.')?;
        Some(Plug {
            node: self.node(name)?,
            attr,
        })
    }

    fn set_attr(&mut self, args: &[&'a str]) -> Result<(), String> {
        let Some(index) = args.iter().position(|word| {
            value(word).contains('.') && (word.starts_with('"') || word.starts_with('.'))
        }) else {
            return Ok(());
        };
        let key = value(args[index]);
        let (node, key) = if let Some(relative) = key.strip_prefix('.') {
            (self.current, relative)
        } else {
            let Some((name, key)) = key.split_once('.') else {
                return Ok(());
            };
            (self.node(name), key)
        };
        let mut data = &args[index + 1..];
        let mut data_type = None;
        if data.starts_with(&["-type"]) {
            data_type = data.get(1).map(|name| value(name));
            data = data.get(2..).ok_or("Maya setAttr is missing its type")?;
        }
        let Some(node) = node else {
            if self.default_colors_selected && key == "wsn" && data.len() == 1 {
                let space = value(data[0]);
                if space.len() > 128 {
                    return Err("Maya color space label exceeds scene budget".into());
                }
                self.color_space = Some(space);
            }
            return Ok(());
        };
        let node = &mut self.nodes[node];
        if node.kind == "mesh" {
            let root = key.split('[').next().unwrap_or(key);
            if matches!(root, "vt" | "vrts" | "ed" | "edge" | "fc" | "face") {
                let supported_type = match root {
                    "vt" | "vrts" => matches!(data_type, None | Some("float3" | "double3")),
                    "fc" | "face" => data.is_empty() || data_type == Some("polyFaces"),
                    _ => matches!(data_type, None | Some("long3" | "short3")),
                };
                if !supported_type {
                    return Err("invalid Maya mesh attribute type".into());
                }
                if let Some(size) = flag(&args[..index], "-s", "-size") {
                    let size = size.parse().map_err(|_| "invalid Maya array size")?;
                    if node.sizes.len() == MAX_NODE_RECORDS {
                        return Err("Maya mesh size declaration budget exceeded".into());
                    }
                    node.sizes.push((root, size));
                }
            }
        }
        if data.is_empty() {
            return Ok(());
        }
        if matches!(
            node.kind,
            "mesh"
                | "transform"
                | "joint"
                | "displayLayer"
                | "polyPlane"
                | "groupParts"
                | "standardSurface"
                | "lambert"
                | "blinn"
                | "phong"
                | "surfaceShader"
        ) {
            if node.attrs.len() == MAX_NODE_RECORDS {
                return Err("Maya node attribute budget exceeded".into());
            }
            node.attrs
                .push((key, data.iter().map(|word| value(word)).collect()));
        }
        Ok(())
    }

    pub fn input(&self, node: usize, attrs: &[&str]) -> Option<Plug<'a>> {
        self.incoming[node]
            .iter()
            .rev()
            .find(|(_, attr)| attrs.contains(attr))
            .map(|(source, _)| *source)
    }
}

fn maya_uid(uid: &str) -> Option<&str> {
    (uid.len() == 36
        && uid.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        }))
    .then_some(uid)
}

pub(super) fn number(raw: &str) -> Result<f64, String> {
    let n: f64 = raw.parse().map_err(|_| "invalid Maya number")?;
    n.is_finite()
        .then_some(n)
        .ok_or_else(|| "non-finite Maya number".into())
}

pub(super) fn triple(words: &[&str]) -> Result<[f64; 3], String> {
    let [x, y, z] = words else {
        return Err("Maya attribute is not a triple".into());
    };
    Ok([number(x)?, number(y)?, number(z)?])
}
