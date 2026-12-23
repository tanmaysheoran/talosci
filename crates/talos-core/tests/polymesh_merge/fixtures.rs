use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use talos_core::cas::Hash;
use talos_core::objects::ActorType;
use talos_core::polymesh::view::writer::{
    format_neighbour_labels, write_boundary_fresh, write_faces_fresh, write_labels_fresh,
    write_points_fresh, MeshHeaderCounts,
};
use talos_core::polymesh::view::NeighbourPadding;
use talos_core::repo::{AddOptions, TalosRepo};

pub const MESH_DIR: &str = "case/constant/polyMesh";

pub fn encode_pt(p: [f64; 3]) -> [u8; 24] {
    let mut out = [0u8; 24];
    out[0..8].copy_from_slice(&p[0].to_le_bytes());
    out[8..16].copy_from_slice(&p[1].to_le_bytes());
    out[16..24].copy_from_slice(&p[2].to_le_bytes());
    out
}

pub fn build_strip(nx: usize, ny: usize, nz: usize) -> (Vec<[f64; 3]>, Vec<[u32; 4]>) {
    let idx = |x: usize, y: usize, z: usize| -> u32 {
        (x + y * (nx + 1) + z * (nx + 1) * (ny + 1)) as u32
    };
    let mut points = Vec::new();
    for z in 0..=nz {
        for y in 0..=ny {
            for x in 0..=nx {
                points.push([x as f64, y as f64, z as f64]);
            }
        }
    }
    let perms = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let mut tets = Vec::new();
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                for perm in perms {
                    let mut c = [x, y, z];
                    let v0 = idx(c[0], c[1], c[2]);
                    c[perm[0]] += 1;
                    let v1 = idx(c[0], c[1], c[2]);
                    c[perm[1]] += 1;
                    let v2 = idx(c[0], c[1], c[2]);
                    c[perm[2]] += 1;
                    let v3 = idx(c[0], c[1], c[2]);
                    tets.push([v0, v1, v2, v3]);
                }
            }
        }
    }
    (points, tets)
}

pub fn write_tets_mesh(dir: &Path, points: &[[f64; 3]], tets: &[[u32; 4]]) {
    fs::create_dir_all(dir).unwrap();
    let triples: Vec<[u8; 24]> = points.iter().copied().map(encode_pt).collect();
    let mut face_map: BTreeMap<[u32; 3], Vec<(u32, [u32; 3])>> = BTreeMap::new();
    for (cid, &tet) in tets.iter().enumerate() {
        let p0 = points[tet[0] as usize];
        let p1 = points[tet[1] as usize];
        let p2 = points[tet[2] as usize];
        let p3 = points[tet[3] as usize];
        let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let cross = |a: [f64; 3], b: [f64; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let det = dot(sub(p1, p0), cross(sub(p2, p0), sub(p3, p0)));
        let t = if det >= 0.0 {
            tet
        } else {
            [tet[0], tet[2], tet[1], tet[3]]
        };
        let local_faces = [
            [t[1], t[2], t[3]],
            [t[0], t[3], t[2]],
            [t[0], t[1], t[3]],
            [t[0], t[2], t[1]],
        ];
        for f in local_faces {
            let mut key = f;
            key.sort_unstable();
            face_map.entry(key).or_default().push((cid as u32, f));
        }
    }
    let mut internal = Vec::new();
    let mut boundary = Vec::new();
    for (_, uses) in face_map {
        if uses.len() == 2 {
            let (c0, f0) = uses[0];
            let (c1, f1) = uses[1];
            if c0 < c1 {
                internal.push((c0, c1, f0));
            } else {
                internal.push((c1, c0, f1));
            }
        } else {
            boundary.push((uses[0].0, uses[0].1));
        }
    }
    internal.sort_by_key(|&(o, n, _)| (o, n));
    let n_internal = internal.len();
    let mut offsets = vec![0u32];
    let mut labels = Vec::new();
    let mut owners = Vec::new();
    let mut neighbours = Vec::new();
    for (o, n, f) in internal {
        labels.extend(f);
        offsets.push(labels.len() as u32);
        owners.push(o);
        neighbours.push(n);
    }
    for (o, f) in &boundary {
        labels.extend(*f);
        offsets.push(labels.len() as u32);
        owners.push(*o);
    }
    write_points_fresh("constant/polyMesh", &triples, &dir.join("points")).unwrap();
    write_faces_fresh("constant/polyMesh", &offsets, &labels, &dir.join("faces")).unwrap();
    let counts = MeshHeaderCounts {
        n_points: points.len(),
        n_cells: tets.len(),
        n_faces: owners.len(),
        n_internal,
    };
    write_labels_fresh(
        "constant/polyMesh",
        "owner",
        counts,
        &owners,
        &dir.join("owner"),
    )
    .unwrap();
    let nei = format_neighbour_labels(&neighbours, owners.len(), NeighbourPadding::InternalOnly);
    write_labels_fresh(
        "constant/polyMesh",
        "neighbour",
        counts,
        &nei,
        &dir.join("neighbour"),
    )
    .unwrap();
    write_boundary_fresh(
        "constant/polyMesh",
        &[(
            "wall".into(),
            "wall".into(),
            n_internal,
            boundary.len(),
            vec![],
        )],
        &dir.join("boundary"),
    )
    .unwrap();
}

pub fn write_points_only(dir: &Path, points: &[[f64; 3]]) {
    let triples: Vec<[u8; 24]> = points.iter().copied().map(encode_pt).collect();
    write_points_fresh("constant/polyMesh", &triples, &dir.join("points")).unwrap();
}

pub fn mark_direct(root: &Path, enable_delta: bool) -> TalosRepo {
    let cfg_path = root.join(".talos/config.toml");
    let mut cfg = talos_core::repo::config::RepoConfig::load(&cfg_path).unwrap();
    cfg.codec.polymesh_delta = enable_delta;
    cfg.merge.mesh.authoritative_paths = vec![MESH_DIR.into()];
    cfg.save(&cfg_path).unwrap();
    TalosRepo::open(root).unwrap()
}

pub fn commit_all(repo: &TalosRepo, msg: &str) -> Hash {
    repo.add(&[".".into()], &AddOptions::default()).unwrap();
    repo.commit(
        msg,
        Some("Engineer"),
        ActorType::Human,
        vec![],
        None,
        vec![],
    )
    .unwrap()
}
