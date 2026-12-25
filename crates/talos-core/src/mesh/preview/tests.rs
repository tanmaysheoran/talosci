use std::collections::HashMap;

use proptest::prelude::*;

use super::{decode_preview, preview_binary_stl, PreviewMesh};
use crate::cas::InMemoryChunkStore;
use crate::mesh::stl::build_binary_stl_from_tris;
use crate::mesh::{encode_file, MeshCodecConfig};
use crate::objects::ArtifactKind;

mod colors;
mod simplification;

type Tri = [[f32; 3]; 3];

fn stl(tris: &[Tri]) -> Vec<u8> {
    colored_stl("preview fixture", tris, |_| 0)
}

fn colored_stl(header: &str, tris: &[Tri], attr: impl Fn(usize) -> u16) -> Vec<u8> {
    let records: Vec<_> = tris
        .iter()
        .enumerate()
        .map(|(index, tri)| ([0.0; 3], *tri, attr(index)))
        .collect();
    build_binary_stl_from_tris(header, &records, b"")
}

fn preview_as(name: &str, bytes: &[u8], encoding: &str, target: u32) -> PreviewMesh {
    let store = InMemoryChunkStore::new();
    let config = MeshCodecConfig {
        enabled: encoding != "raw-cdc",
        enforce_min_size: false,
        enforce_size_gate: false,
        ugrid: encoding == "ugrid-v1",
        ..MeshCodecConfig::default()
    };
    let out = encode_file(name, ArtifactKind::CadStl, bytes, &config, &store).unwrap();
    assert_eq!(out.layout.encoding_name(), encoding);
    decode_preview(&out.layout, &store, target).unwrap()
}

fn all_stl_paths(bytes: &[u8], target: u32) -> [PreviewMesh; 3] {
    [
        preview_binary_stl(bytes, target).unwrap(),
        preview_as("part.stl", bytes, "raw-cdc", target),
        preview_as("part.stl", bytes, "mesh-cells-v1", target),
    ]
}

fn grid(
    nu: usize,
    nv: usize,
    keep: impl Fn(usize, usize) -> bool,
    point: impl Fn(usize, usize) -> [f32; 3],
) -> Vec<Tri> {
    let mut tris = Vec::new();
    for i in 0..nu {
        for j in (0..nv).filter(|&j| keep(i, j)) {
            let [a, b, c, d] =
                [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(i, j)| point(i, j));
            tris.push([a, b, c]);
            tris.push([a, c, d]);
        }
    }
    tris
}

fn sphere(center: [f32; 3], radius: f32, n: usize) -> Vec<Tri> {
    let mut tris = grid(
        2 * n,
        n,
        |_, _| true,
        |i, j| {
            let (theta, phi) = (turn(i % (2 * n), 2 * n), 0.5 * turn(j, n));
            let ring = if j == 0 || j == n { 0.0 } else { phi.sin() };
            [
                center[0] + radius * ring * theta.cos(),
                center[1] + radius * ring * theta.sin(),
                center[2] - radius * phi.cos(),
            ]
        },
    );
    tris.retain(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]);
    tris
}

fn cuboid(origin: [f32; 3], size: [f32; 3], n: usize) -> Vec<Tri> {
    let mut tris = Vec::new();
    for axis in 0..3 {
        for side in [0, n] {
            let face = grid(
                n,
                n,
                |_, _| true,
                |i, j| {
                    let mut at = [0; 3];
                    at[axis] = side;
                    at[(axis + 1) % 3] = i;
                    at[(axis + 2) % 3] = j;
                    [0, 1, 2].map(|a| origin[a] + size[a] * at[a] as f32 / n as f32)
                },
            );
            tris.extend(
                face.into_iter()
                    .map(|[a, b, c]| if side == 0 { [a, c, b] } else { [a, b, c] }),
            );
        }
    }
    tris
}

fn turn(i: usize, n: usize) -> f32 {
    std::f32::consts::TAU * i as f32 / n as f32
}

#[derive(Debug, PartialEq, Eq)]
struct Topology {
    components: usize,
    euler: i64,
    boundary_loops: usize,
    irregular_edges: usize,
}

fn triangles(mesh: &PreviewMesh) -> Vec<Tri> {
    let point = |&v: &u32| -> [f32; 3] {
        let at = 3 * v as usize;
        mesh.positions[at..at + 3].try_into().unwrap()
    };
    mesh.indices
        .chunks_exact(3)
        .map(|face| [point(&face[0]), point(&face[1]), point(&face[2])])
        .collect()
}

fn topology(tris: &[Tri]) -> Topology {
    let mut ids: HashMap<[u32; 3], usize> = HashMap::new();
    let faces: Vec<[usize; 3]> = tris
        .iter()
        .map(|tri| {
            tri.map(|p| {
                let next = ids.len();
                *ids.entry(p.map(|x| (x + 0.0).to_bits())).or_insert(next)
            })
        })
        .collect();
    let mut edges: HashMap<(usize, usize), usize> = HashMap::new();
    for [a, b, c] in &faces {
        for (x, y) in [(a, b), (b, c), (c, a)] {
            *edges.entry((*x.min(y), *x.max(y))).or_default() += 1;
        }
    }
    let boundary: Vec<_> = edges.iter().filter(|e| *e.1 == 1).map(|e| *e.0).collect();
    let loop_groups = groups(ids.len(), boundary.iter().copied());
    let isolated = ids.len()
        - boundary
            .iter()
            .flat_map(|&(a, b)| [a, b])
            .collect::<std::collections::HashSet<_>>()
            .len();
    Topology {
        components: groups(ids.len(), edges.keys().copied()),
        euler: ids.len() as i64 - edges.len() as i64 + faces.len() as i64,
        boundary_loops: loop_groups - isolated,
        irregular_edges: edges.values().filter(|&&count| count > 2).count(),
    }
}

fn groups(count: usize, edges: impl Iterator<Item = (usize, usize)>) -> usize {
    fn root(parent: &mut [usize], mut v: usize) -> usize {
        while parent[v] != v {
            parent[v] = parent[parent[v]];
            v = parent[v];
        }
        v
    }
    let mut parent: Vec<usize> = (0..count).collect();
    let mut total = count;
    for (a, b) in edges {
        let (a, b) = (root(&mut parent, a), root(&mut parent, b));
        if a != b {
            parent[a] = b;
            total -= 1;
        }
    }
    total
}

fn volume(tris: &[Tri]) -> f64 {
    tris.iter()
        .map(|tri| {
            let [a, b, c] = tri.map(|p| p.map(f64::from));
            super::quadric::dot(a, super::quadric::cross(b, c)) / 6.0
        })
        .sum()
}

fn assert_consistent(mesh: &PreviewMesh) {
    assert_eq!(mesh.positions.len(), 3 * mesh.vertex_count as usize);
    assert_eq!(mesh.normals.len(), mesh.positions.len());
    assert_eq!(mesh.indices.len(), 3 * mesh.preview_triangle_count as usize);
    assert!(mesh.indices.iter().all(|&v| v < mesh.vertex_count));
    assert!(mesh.positions.iter().all(|x| x.is_finite()));
    for normal in mesh.normals.chunks_exact(3) {
        let length: f32 = normal.iter().map(|x| x * x).sum();
        assert!((length - 1.0).abs() < 1e-4);
    }
    if let Some(colors) = &mesh.vertex_colors {
        assert_eq!(colors.len(), mesh.positions.len());
        assert!(colors.iter().all(|c| (0.0..=1.0).contains(c)));
    }
}
