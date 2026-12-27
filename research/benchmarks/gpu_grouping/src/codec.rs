use rayon::prelude::*;
use talos_core::cas::{
    chunk_ranges, AuxStreamLayout, ChunkSink, ChunkSource, Hash, InMemoryChunkStore, Layout,
    LayoutBody, OrdStreamLayout,
};
use talos_core::mesh::aux::{encode_aux_section, CellAuxData};
use talos_core::mesh::canon::{compute_geom_hash, CanonicalTriangle as Triangle};
use talos_core::mesh::cell::{encode_cell_geom, EncodedCellGeom};
use talos_core::mesh::head::{encode_head_blob, HeadBlob};
use talos_core::mesh::normals::{choose_best_predictor, predict_normal};
use talos_core::mesh::ord::encode_ord_section;
use talos_core::mesh::segment::segment_into_cells;
use talos_core::mesh::stl::BinaryStl;
use talos_core::mesh::{decode_layout, encode_binary_stl, MeshCodecConfig};

pub struct Cell {
    geometry: EncodedCellGeom,
    aux: Vec<u8>,
    ord: Vec<u8>,
    trivial: bool,
    identity: bool,
}

pub struct Payload {
    pub chunks: Vec<Vec<u8>>,
    pub cells: usize,
    pub geom_hash: Hash,
    predictor: u8,
    bounds: Vec<[[u32; 3]; 2]>,
}

pub fn present(
    mesh: &BinaryStl,
    geometry: EncodedCellGeom,
    predictor: u8,
    start: usize,
    ids: impl Iterator<Item = (u32, u8)>,
) -> Cell {
    let count = geometry.tri_count as usize;
    let mut aux = CellAuxData {
        rots: Vec::with_capacity(count),
        normal_residuals: Vec::with_capacity(count),
        attrs: Vec::with_capacity(count),
    };
    let mut dests = Vec::with_capacity(count);
    let mut identity = true;
    for (pos, (id, rot)) in (start..).zip(ids) {
        let i = id as usize;
        let predicted = predict_normal(predictor, mesh.vertices[i]).unwrap();
        aux.rots.push(rot);
        aux.attrs.push(mesh.attrs[i]);
        aux.normal_residuals
            .push(std::array::from_fn(|j| mesh.normals[i][j] ^ predicted[j]));
        dests.push(id);
        identity &= i == pos;
    }
    Cell {
        geometry,
        trivial: aux.is_trivial(),
        aux: encode_aux_section(&aux).unwrap(),
        identity,
        ord: encode_ord_section(&dests).unwrap(),
    }
}

pub fn encode(mesh: &BinaryStl, sorted: &[Triangle]) -> Payload {
    let geom_hash = compute_geom_hash(sorted);
    let predictor = choose_best_predictor(mesh);
    let cells: Vec<_> = segment_into_cells(sorted)
        .into_par_iter()
        .map(|range| {
            let tris = &sorted[range.clone()];
            present(
                mesh,
                encode_cell_geom(tris).unwrap(),
                predictor,
                range.start,
                tris.iter().map(|t| (t.file_idx, t.rot)),
            )
        })
        .collect();
    assemble(mesh, geom_hash, predictor, cells)
}

pub fn assemble(mesh: &BinaryStl, geom_hash: Hash, predictor: u8, cells: Vec<Cell>) -> Payload {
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
    let mut bounds = Vec::with_capacity(count);
    for cell in cells {
        bounds.push([
            cell.geometry.bbox_min.map(f32::to_bits),
            cell.geometry.bbox_max.map(f32::to_bits),
        ]);
        chunks.push(cell.geometry.bytes);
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
        predictor,
        bounds,
    }
}

pub fn compress(chunks: &[Vec<u8>]) -> Vec<Option<Vec<u8>>> {
    chunks.iter().map(|chunk| compress_chunk(chunk)).collect()
}

pub fn compress_chunk(chunk: &[u8]) -> Option<Vec<u8>> {
    (chunk.len() >= 128)
        .then(|| zstd::bulk::compress(chunk, 3).unwrap())
        .filter(|compressed| compressed.len() < chunk.len() * 95 / 100)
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
            geom_hash,
            cells,
            aux,
            ord,
            head,
            normals,
            ..
        } = &self.layout.body
        else {
            unreachable!()
        };
        assert_eq!(payload.geom_hash, *geom_hash);
        assert_eq!(payload.cells, cells.len());
        assert_eq!(payload.predictor, normals.predictor);
        for (cell, bounds) in cells.iter().zip(&payload.bounds) {
            assert_eq!(cell.bbox_min.map(f32::to_bits), bounds[0]);
            assert_eq!(cell.bbox_max.map(f32::to_bits), bounds[1]);
        }
        let mut ordered = vec![head.hash];
        ordered.extend(cells.iter().map(|c| c.geom));
        if let AuxStreamLayout::Stream { chunks, .. } = aux {
            ordered.extend(chunks.iter().map(|c| c.hash));
        }
        if let OrdStreamLayout::Stream { chunks, .. } = ord {
            ordered.extend(chunks.iter().map(|c| c.hash));
        }
        assert_eq!(ordered.len(), frames.len());
        assert_eq!(payload.chunks.len(), frames.len());
        let decoded = InMemoryChunkStore::new();
        let mut bytes = 0;
        for ((chunk, frame), expected) in payload.chunks.iter().zip(frames).zip(ordered) {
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
            assert_eq!(hash, expected);
            assert!(self.reference.get(&hash).unwrap() == restored);
        }
        assert_eq!(decoded.len(), self.reference.len());
        assert!(decode_layout(&self.layout, &decoded).unwrap() == raw);
        bytes
    }
}
