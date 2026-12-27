use rayon::prelude::*;
use talos_core::cas::{
    chunk_ranges, ChunkSink, ChunkSource, Hash, InMemoryChunkStore, Layout, LayoutBody,
};
use talos_core::mesh::aux::{encode_aux_section, CellAuxData};
use talos_core::mesh::canon::{compute_geom_hash, CanonicalTriangle as Triangle};
use talos_core::mesh::cell::encode_cell_geom;
use talos_core::mesh::head::{encode_head_blob, HeadBlob};
use talos_core::mesh::normals::{choose_best_predictor, predict_normal};
use talos_core::mesh::ord::encode_ord_section;
use talos_core::mesh::segment::segment_into_cells;
use talos_core::mesh::stl::BinaryStl;
use talos_core::mesh::{decode_layout, encode_binary_stl, MeshCodecConfig};

struct Cell {
    geometry: Vec<u8>,
    aux: Vec<u8>,
    ord: Vec<u8>,
    trivial: bool,
    identity: bool,
}

pub struct Payload {
    pub chunks: Vec<Vec<u8>>,
    pub cells: usize,
    pub geom_hash: Hash,
}

pub fn encode(mesh: &BinaryStl, sorted: &[Triangle]) -> Payload {
    let geom_hash = compute_geom_hash(sorted);
    let predictor = choose_best_predictor(mesh);
    let cells: Vec<_> = segment_into_cells(sorted)
        .into_par_iter()
        .map(|range| {
            let tris = &sorted[range.clone()];
            let geometry = encode_cell_geom(tris).unwrap().bytes;
            let mut aux = CellAuxData {
                rots: Vec::with_capacity(tris.len()),
                normal_residuals: Vec::with_capacity(tris.len()),
                attrs: Vec::with_capacity(tris.len()),
            };
            let mut dests = Vec::with_capacity(tris.len());
            let mut identity = true;
            for (pos, t) in range.zip(tris) {
                let i = t.file_idx as usize;
                let predicted = predict_normal(predictor, mesh.vertices[i]).unwrap();
                aux.rots.push(t.rot);
                aux.attrs.push(mesh.attrs[i]);
                aux.normal_residuals
                    .push(std::array::from_fn(|j| mesh.normals[i][j] ^ predicted[j]));
                dests.push(t.file_idx);
                identity &= i == pos;
            }
            Cell {
                geometry,
                trivial: aux.is_trivial(),
                aux: encode_aux_section(&aux).unwrap(),
                identity,
                ord: encode_ord_section(&dests).unwrap(),
            }
        })
        .collect();
    let mut chunks = vec![encode_head_blob(&HeadBlob {
        header: mesh.header,
        declared_count: mesh.declared_count,
        trailer: mesh.trailer.clone(),
    })];
    let count = cells.len();
    let keep_aux = cells.iter().any(|c| !c.trivial);
    let keep_ord = cells.iter().any(|c| !c.identity);
    let mut aux = Vec::new();
    let mut ord = Vec::new();
    for cell in cells {
        chunks.push(cell.geometry);
        if keep_aux {
            aux.extend(cell.aux);
        }
        if keep_ord {
            ord.extend(cell.ord);
        }
    }
    for stream in [aux, ord] {
        for block in chunk_ranges(&stream) {
            chunks.push(stream[block.offset..block.offset + block.length].to_vec());
        }
    }
    Payload {
        chunks,
        cells: count,
        geom_hash,
    }
}

pub fn compress(chunks: &[Vec<u8>]) -> Vec<Option<Vec<u8>>> {
    chunks
        .iter()
        .map(|chunk| {
            (chunk.len() >= 128)
                .then(|| zstd::bulk::compress(chunk, 3).unwrap())
                .filter(|compressed| compressed.len() < chunk.len() * 95 / 100)
        })
        .collect()
}

pub struct Oracle {
    layout: Layout,
    reference: InMemoryChunkStore,
}

impl Oracle {
    pub fn new(mesh: &BinaryStl) -> Self {
        let reference = InMemoryChunkStore::new();
        let cfg = MeshCodecConfig {
            enforce_min_size: false,
            enforce_size_gate: false,
            ..Default::default()
        };
        let layout = encode_binary_stl(mesh, &cfg, &reference).unwrap().layout;
        assert!(matches!(layout.body, LayoutBody::MeshCellsV1 { .. }));
        Self { layout, reference }
    }

    pub fn verify(&self, raw: &[u8], payload: &Payload, frames: &[Option<Vec<u8>>]) -> usize {
        let LayoutBody::MeshCellsV1 {
            geom_hash, cells, ..
        } = &self.layout.body
        else {
            unreachable!()
        };
        assert_eq!(payload.geom_hash, *geom_hash);
        assert_eq!(payload.cells, cells.len());
        assert_eq!(payload.chunks.len(), frames.len());
        let decoded = InMemoryChunkStore::new();
        let mut bytes = 0;
        for (chunk, frame) in payload.chunks.iter().zip(frames) {
            let restored = match frame {
                Some(zstd) => {
                    bytes += 1 + zstd.len();
                    zstd::bulk::decompress(zstd, chunk.len()).unwrap()
                }
                None => {
                    bytes += 1 + chunk.len();
                    chunk.clone()
                }
            };
            assert!(restored == *chunk);
            let hash = decoded.put(&restored).unwrap().hash;
            assert!(self.reference.get(&hash).unwrap() == restored);
        }
        assert_eq!(decoded.len(), self.reference.len());
        assert!(decode_layout(&self.layout, &decoded).unwrap() == raw);
        bytes
    }
}
