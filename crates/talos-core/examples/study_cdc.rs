//! Geometry benchmark controls using Talos' disk CAS and point payload parser.

use std::error::Error;
use std::io::{self, Read, Write};
use std::path::Path;
use std::{env, fs};
use talos_core::cas::{
    ChunkSink, ChunkSource, FsChunkStore, FsObjectStore, Hash, Layout, LayoutBody,
};
use talos_core::polymesh::foam::{bad, mmap, points_payload};

const WIDTH: usize = 24;
const BLOCK: usize = 262_144;
const LEVEL: i32 = 3;
const SHUFFLE: &[u8; 8] = b"TLSBSH01";
const XOR: &[u8; 8] = b"TLSXOR01";

fn cdc_encode(input: &Path, store: &Path) -> Result<(), Box<dyn Error>> {
    let input = mmap(input)?;
    let chunks = FsChunkStore::new(store.join("chunks"))?.put_stream(&input)?;
    let layout = Layout::raw_cdc(Hash::of_bytes(&input), input.len() as u64, chunks);
    let hash = FsObjectStore::new(store.join("objects"))?.put(&layout)?;
    println!("{}", hash.to_hex());
    Ok(())
}

fn cdc_decode(store: &Path, hash: &Path, output: &Path) -> Result<(), Box<dyn Error>> {
    let hash = Hash::from_hex(hash.to_str().ok_or("invalid layout hash")?)?;
    let layout: Layout = FsObjectStore::new(store.join("objects"))?.get(&hash)?;
    let LayoutBody::RawCdc { chunks } = layout.body else {
        return Err("expected raw-cdc layout".into());
    };
    let bytes = FsChunkStore::new(store.join("chunks"))?.get_stream(&chunks)?;
    if bytes.len() as u64 != layout.size_bytes || Hash::of_bytes(&bytes) != layout.content_hash {
        return Err("CDC decoded file identity mismatch".into());
    }
    write_synced(output, &bytes)?;
    Ok(())
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut output = fs::File::create_new(path)?;
    output.write_all(bytes)?;
    output.sync_all()
}

fn xor_overlap(data: &mut [u8], base: &[u8], offset: usize) {
    for (target, base) in data.iter_mut().zip(base.get(offset..).unwrap_or_default()) {
        *target ^= base;
    }
}

// Magic, target size / payload prefix / payload size, target BLAKE3, optional base BLAKE3,
// raw prefix, length-prefixed zstd frames, raw suffix, and BLAKE3 of all preceding bytes.
fn shuffle_encode(base: Option<&Path>, input: &Path, patch: &Path) -> io::Result<()> {
    let input_map = mmap(input)?;
    let data = points_payload(&input_map, input)?;
    let prefix = data.as_ptr() as usize - input_map.as_ptr() as usize;
    let base_map = base.map(mmap).transpose()?;
    let mut patch_bytes = Vec::new();
    patch_bytes.extend_from_slice(if base.is_some() { XOR } else { SHUFFLE });
    for value in [input_map.len(), prefix, data.len()] {
        patch_bytes.extend_from_slice(&(value as u64).to_le_bytes());
    }
    patch_bytes.extend_from_slice(Hash::of_bytes(&input_map).as_bytes());
    let base_data = match (base, &base_map) {
        (Some(path), Some(map)) => {
            patch_bytes.extend_from_slice(Hash::of_bytes(map).as_bytes());
            points_payload(map, path)?
        }
        _ => &[],
    };
    patch_bytes.extend_from_slice(&input_map[..prefix]);
    let mut compressor = zstd::bulk::Compressor::new(LEVEL)?;
    for (index, block) in data.chunks(BLOCK * WIDTH).enumerate() {
        let mut residual = block.to_vec();
        xor_overlap(&mut residual, base_data, index * BLOCK * WIDTH);
        let mut planes = vec![0; block.len()];
        for (lane, plane) in planes.chunks_exact_mut(block.len() / WIDTH).enumerate() {
            for (byte, point) in plane.iter_mut().zip(residual.chunks_exact(WIDTH)) {
                *byte = point[lane];
            }
        }
        let compressed = compressor.compress(&planes)?;
        patch_bytes.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        patch_bytes.extend_from_slice(&compressed);
    }
    patch_bytes.extend_from_slice(&input_map[prefix + data.len()..]);
    patch_bytes.extend_from_slice(Hash::of_bytes(&patch_bytes).as_bytes());
    write_synced(patch, &patch_bytes)
}

fn read<const N: usize>(input: &mut &[u8]) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn take<'a>(input: &mut &'a [u8], size: usize) -> io::Result<&'a [u8]> {
    let (data, rest) = input
        .split_at_checked(size)
        .ok_or_else(|| bad("truncated ablation patch"))?;
    *input = rest;
    Ok(data)
}

fn shuffle_decode(base: Option<&Path>, patch: &Path, output: &Path) -> io::Result<()> {
    let patch = mmap(patch)?;
    let (mut payload, checksum) = patch
        .split_at_checked(patch.len().saturating_sub(32))
        .unwrap();
    if Hash::of_bytes(payload).as_bytes() != checksum {
        return Err(bad("ablation patch checksum mismatch"));
    }
    if &read::<8>(&mut payload)? != if base.is_some() { XOR } else { SHUFFLE } {
        return Err(bad("ablation patch format mismatch"));
    }
    let size = u64::from_le_bytes(read(&mut payload)?) as usize;
    let prefix = u64::from_le_bytes(read(&mut payload)?) as usize;
    let data_size = u64::from_le_bytes(read(&mut payload)?) as usize;
    let suffix = size
        .checked_sub(prefix)
        .and_then(|size| size.checked_sub(data_size))
        .filter(|_| data_size % WIDTH == 0)
        .ok_or_else(|| bad("invalid ablation payload dimensions"))?;
    let digest = read::<32>(&mut payload)?;
    let base_map = base.map(mmap).transpose()?;
    let base_data = match (base, &base_map) {
        (Some(path), Some(map)) => {
            if Hash::of_bytes(map).as_bytes() != &read::<32>(&mut payload)? {
                return Err(bad("ablation base checksum mismatch"));
            }
            points_payload(map, path)?
        }
        _ => &[],
    };
    let mut bytes = take(&mut payload, prefix)?.to_vec();
    let mut decompressor = zstd::bulk::Decompressor::new()?;
    for offset in (0..data_size).step_by(WIDTH * BLOCK) {
        let size = (data_size - offset).min(WIDTH * BLOCK);
        let frame_size = u32::from_le_bytes(read(&mut payload)?) as usize;
        let planes = decompressor.decompress(take(&mut payload, frame_size)?, size)?;
        if planes.len() != size {
            return Err(bad("incorrect ablation frame size"));
        }
        let start = bytes.len();
        bytes.resize(start + size, 0);
        let block = &mut bytes[start..];
        for (lane, plane) in planes.chunks_exact(size / WIDTH).enumerate() {
            for (&byte, point) in plane.iter().zip(block.chunks_exact_mut(WIDTH)) {
                point[lane] = byte;
            }
        }
        xor_overlap(block, base_data, offset);
    }
    if payload.len() != suffix {
        return Err(bad("incorrect ablation trailer size"));
    }
    bytes.extend_from_slice(payload);
    if Hash::of_bytes(&bytes).as_bytes() != &digest {
        return Err(bad("ablation decoded file checksum mismatch"));
    }
    write_synced(output, &bytes)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.iter().map(Path::new).collect::<Vec<_>>().as_slice() {
        [cmd, target, store] if cmd == &Path::new("cdc-encode") => cdc_encode(target, store),
        [cmd, store, hash, out] if cmd == &Path::new("cdc-decode") => cdc_decode(store, hash, out),
        [cmd, target, patch] if cmd == &Path::new("shuffle-encode") => {
            Ok(shuffle_encode(None, target, patch)?)
        }
        [cmd, patch, out] if cmd == &Path::new("shuffle-decode") => {
            Ok(shuffle_decode(None, patch, out)?)
        }
        [cmd, base, target, patch] if cmd == &Path::new("xor-encode") => {
            Ok(shuffle_encode(Some(base), target, patch)?)
        }
        [cmd, base, patch, out] if cmd == &Path::new("xor-decode") => {
            Ok(shuffle_decode(Some(base), patch, out)?)
        }
        _ => Err(
            "expected cdc-{encode,decode}, shuffle-{encode,decode}, or xor-{encode,decode}".into(),
        ),
    }
}
