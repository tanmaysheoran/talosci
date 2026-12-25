use std::collections::BTreeMap;

use super::syntax::{number, triple, Document, Node, Plug};
use super::MAX_TRIANGLES;

const MAX_FACE_EDGES: usize = 128;
const MAX_ROWS: usize = 600_000;

pub(super) struct Topology {
    pub points: Vec<[f64; 3]>,
    pub faces: Vec<Vec<usize>>,
    pub generator: Option<usize>,
}

pub(super) fn read(document: &Document, node: usize, work: &mut usize) -> Result<Topology, String> {
    let mesh = &document.nodes[node];
    if mesh
        .attrs
        .iter()
        .any(|(key, _)| matches!(key.split('[').next(), Some("pt" | "pnts")))
    {
        return Err("Maya meshes with edited construction offsets were omitted".into());
    }
    if let Some(source) = document.input(node, &["i", "inMesh"]) {
        let generator = plane_source(document, source)?;
        return plane(document, generator, work);
    }
    let mesh = explicit(mesh)?;
    charge(work, mesh.faces.iter().map(|face| face.len().pow(3)).sum())?;
    Ok(mesh)
}

fn charge(work: &mut usize, cost: usize) -> Result<(), String> {
    *work = work.saturating_add(cost);
    if *work > super::MAX_WORK {
        return Err("Maya triangulation budget exceeded".into());
    }
    Ok(())
}

fn plane_source<'a>(document: &Document<'a>, mut source: Plug<'a>) -> Result<usize, String> {
    for _ in 0..128 {
        let node = document
            .nodes
            .get(source.node)
            .ok_or("unresolved Maya mesh input")?;
        if !matches!(node.attr(&["nds", "nodeState"]), None | Some(["0"])) {
            return Err("Maya construction node state is unsupported".into());
        }
        match (node.kind, source.attr) {
            ("polyPlane", "out" | "output") if document.incoming[source.node].is_empty() => {
                return Ok(source.node);
            }
            ("groupParts", "og" | "outputGeometry") => {
                source = document
                    .input(source.node, &["ig", "inputGeometry"])
                    .ok_or("unresolved Maya groupParts input")?;
            }
            _ => break,
        }
    }
    Err("Maya meshes requiring unsupported construction history were omitted".into())
}

fn plane(document: &Document, generator: usize, work: &mut usize) -> Result<Topology, String> {
    let node = &document.nodes[generator];
    let default_length = match document.units.as_deref() {
        Some("mm") => 10.,
        Some("cm") | None => 1.,
        Some("m") => 0.01,
        Some("km") => 0.00001,
        Some("in") => 1. / 2.54,
        Some("ft") => 1. / 30.48,
        Some("yd") => 1. / 91.44,
        Some("mi") => 1. / 160934.4,
        Some(_) => return Err("unsupported Maya plane unit".into()),
    };
    let scalar = |aliases, default| match node.attr(aliases) {
        Some([value]) => number(value),
        Some(_) => Err("invalid Maya polyPlane attribute".into()),
        None => Ok(default),
    };
    let w = scalar(&["w", "width"], default_length)?;
    let h = scalar(&["h", "height"], default_length)?;
    let columns = scalar(&["sw", "subdivisionsWidth"], 10.)?;
    let rows = scalar(&["sh", "subdivisionsHeight"], 10.)?;
    if w <= 0.
        || h <= 0.
        || [columns, rows]
            .iter()
            .any(|v| *v < 1. || *v > MAX_TRIANGLES as f64 || v.fract() != 0.)
    {
        return Err("missing or invalid Maya polyPlane dimensions or subdivisions".into());
    }
    if let Some(axis) = node.attr(&["ax", "axis"]) {
        if triple(axis)? != [0., 1., 0.] {
            return Err("Maya polyPlane uses an unsupported axis".into());
        }
    }
    if node
        .attrs
        .iter()
        .any(|(key, _)| matches!(*key, "axx" | "axy" | "axz" | "axisX" | "axisY" | "axisZ"))
    {
        return Err("Maya polyPlane uses unsupported axis edits".into());
    }
    let (columns, rows) = (columns as usize, rows as usize);
    if columns
        .checked_mul(rows)
        .is_none_or(|count| count > MAX_TRIANGLES / 2)
    {
        return Err("Maya polyPlane exceeds scene triangle budget".into());
    }
    charge(work, columns * rows * 4usize.pow(3))?;
    let points = (0..=rows)
        .flat_map(|row| {
            (0..=columns).map(move |column| {
                [
                    w * (column as f64 / columns as f64 - 0.5),
                    0.,
                    h * (0.5 - row as f64 / rows as f64),
                ]
            })
        })
        .collect();
    let faces = (0..rows)
        .flat_map(|row| {
            (0..columns).map(move |column| {
                let start = row * (columns + 1) + column;
                vec![start, start + 1, start + columns + 2, start + columns + 1]
            })
        })
        .collect();
    Ok(Topology {
        points,
        faces,
        generator: Some(generator),
    })
}

fn explicit(node: &Node) -> Result<Topology, String> {
    let mut points = BTreeMap::new();
    let mut edges = BTreeMap::new();
    let mut faces = BTreeMap::new();
    for (key, words) in &node.attrs {
        let Some((attr, range)) = key.split_once('[') else {
            continue;
        };
        match attr {
            "vt" | "vrts" => rows(range, words, &mut points, triple)?,
            "ed" | "edge" => rows(range, words, &mut edges, |row| {
                Ok([index(row[0])?, index(row[1])?])
            })?,
            "fc" | "face" => {
                let (first, last) = span(range)?;
                let polygons = polygons(words)?;
                if polygons.len() != last - first + 1 {
                    return Err("Maya face range does not match its data".into());
                }
                faces.extend((first..=last).zip(polygons));
            }
            _ => {}
        }
    }
    if points.is_empty() || edges.is_empty() || faces.is_empty() {
        return Err("Maya shapes without stored or supported static topology were omitted".into());
    }
    for (aliases, actual) in [
        (["vt", "vrts"], points.len()),
        (["ed", "edge"], edges.len()),
        (["fc", "face"], faces.len()),
    ] {
        if node
            .sizes
            .iter()
            .rev()
            .find(|(name, _)| aliases.contains(name))
            .is_some_and(|(_, declared)| *declared != actual)
        {
            return Err("Maya declared mesh count does not match its topology".into());
        }
    }
    let points = contiguous(points)?;
    let edges = contiguous(edges)?;
    let faces = contiguous(faces)?
        .iter()
        .map(|face| directed_ring(face, &edges, points.len()))
        .collect::<Result<_, _>>()?;
    Ok(Topology {
        points,
        faces,
        generator: None,
    })
}

fn contiguous<T>(rows: BTreeMap<usize, T>) -> Result<Vec<T>, String> {
    rows.into_iter()
        .enumerate()
        .map(|(ordinal, (id, row))| {
            (ordinal == id)
                .then_some(row)
                .ok_or_else(|| "sparse Maya mesh topology".into())
        })
        .collect()
}

pub(super) fn span(text: &str) -> Result<(usize, usize), String> {
    let range = text
        .strip_suffix(']')
        .ok_or("invalid Maya component range")?;
    let (first, last) = range.split_once(':').unwrap_or((range, range));
    let (first, last) = (index(first)?, index(last)?);
    if first > last {
        return Err("inverted Maya component range".into());
    }
    Ok((first, last))
}

fn index(value: &str) -> Result<usize, String> {
    let index: usize = value.parse().map_err(|_| "invalid Maya topology index")?;
    (index < MAX_ROWS)
        .then_some(index)
        .ok_or_else(|| "Maya index exceeds scene budget".into())
}

fn rows<T>(
    range: &str,
    data: &[&str],
    target: &mut BTreeMap<usize, T>,
    parse: impl Fn(&[&str]) -> Result<T, String>,
) -> Result<(), String> {
    let (first, last) = span(range)?;
    if data.len() != (last - first + 1) * 3 {
        return Err("Maya mesh range does not match its data".into());
    }
    for (id, row) in (first..=last).zip(data.chunks_exact(3)) {
        target.insert(id, parse(row)?);
    }
    Ok(())
}

fn polygons(mut words: &[&str]) -> Result<Vec<Vec<i32>>, String> {
    let mut polygons = Vec::new();
    while let [code, rest @ ..] = words {
        let count_index = match *code {
            "f" | "mf" | "mh" | "fc" => 0,
            "mu" | "mc" => 1,
            "h" => return Err("Maya polygons with holes were omitted".into()),
            _ => return Err("unknown Maya polyFaces record".into()),
        };
        let count = rest
            .get(count_index)
            .ok_or("incomplete Maya polyFaces record")?;
        let count: usize = count.parse().map_err(|_| "invalid Maya polyFaces count")?;
        if count > MAX_FACE_EDGES {
            return Err("Maya polygon exceeds scene edge budget".into());
        }
        let end = count_index + 1 + count;
        let data = rest
            .get(count_index + 1..end)
            .ok_or("short Maya polyFaces record")?;
        if *code == "f" {
            if count < 3 || polygons.len() == MAX_TRIANGLES {
                return Err("invalid or excessive Maya polygon topology".into());
            }
            polygons.push(
                data.iter()
                    .map(|word| word.parse::<i32>().map_err(|_| "invalid Maya face edge"))
                    .collect::<Result<_, _>>()?,
            );
        }
        words = &rest[end..];
    }
    Ok(polygons)
}

fn directed_ring(
    face: &[i32],
    edges: &[[usize; 2]],
    vertices: usize,
) -> Result<Vec<usize>, String> {
    let ring: Vec<_> = face
        .iter()
        .map(|&link| {
            let index = if link < 0 { !link } else { link } as usize;
            let &[a, b] = edges
                .get(index)
                .ok_or("Maya face refers to an absent edge")?;
            if a == b || a >= vertices || b >= vertices {
                return Err("Maya edge has invalid endpoints");
            }
            Ok(if link < 0 { [b, a] } else { [a, b] })
        })
        .collect::<Result<_, _>>()?;
    for i in 0..ring.len() {
        if ring[i][1] != ring[(i + 1) % ring.len()][0] {
            return Err("Maya polygon edges do not form a closed ring".into());
        }
    }
    Ok(ring.into_iter().map(|pair| pair[0]).collect())
}
