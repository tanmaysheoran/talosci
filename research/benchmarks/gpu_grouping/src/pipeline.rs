use std::time::Instant;

use serde_json::{json, Value};
use talos_core::cas::Hash;
use talos_core::mesh::canon::canonicalize_and_sort;
use talos_core::mesh::generate_parametric_wing_stl;
use talos_core::mesh::stl::{parse_binary_stl, BinaryStl};

use crate::codec::{compress, encode, Oracle};
use crate::device::{Batch, Gpu};
use crate::grouping::{check_ranks, cpu_index, unpack};

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1e3
}

pub fn edges(n: usize) -> BinaryStl {
    let a = [0u32, 0x80000000, 1];
    let b = [0x7fc01234, 0xff800000, 0x7f800000];
    let c = [0x7fc01235, 0x80000001, 0xffffffff];
    let variants = [
        [a, b, a],
        [b, a, a],
        [a, a, a],
        [b, c, a],
        [b, a, c],
        [c, b, a],
    ];
    BinaryStl {
        header: [13; 80],
        declared_count: n as u32,
        normals: vec![b; n],
        vertices: variants.into_iter().cycle().take(n).collect(),
        attrs: vec![0xf00d; n],
        trailer: vec![0xff, 0x80, 0],
    }
}

fn preflight(gpu: &Gpu) {
    for n in [1, 31, 32, 33, 255, 256, 257, 1025, 32771] {
        let mesh = edges(n);
        let expected = canonicalize_and_sort(&mesh);
        let mut batch = Batch::new(gpu, &mesh);
        for (full, resident) in [(true, false), (false, false), (false, true)] {
            let (words, t) = batch.execute(full, resident);
            assert_eq!(t.up_bytes, if resident { 0 } else { 36 * n as u64 });
            assert_eq!(t.down_bytes, (if full { 40 } else { 4 }) * n as u64);
            check_ranks(&mesh, &words);
            assert!(unpack(&mesh, &words) == expected);
        }
    }
}

fn trial(gpu: &Gpu, name: &str, raw: &[u8], repeats: usize) -> Value {
    let mesh = parse_binary_stl(raw).unwrap();
    let oracle = Oracle::new(&mesh);
    let reference = canonicalize_and_sort(&mesh);
    let start = Instant::now();
    let mut batch = Batch::new(gpu, &mesh);
    let setup_ms = ms(start);
    let mut rows = Vec::new();
    let mut arms = ["cpu", "cpu_index", "full", "compact", "resident"];
    let mut metadata = None;
    for round in 0..=repeats {
        if round != 0 {
            arms.rotate_left(2);
        }
        for arm in arms {
            let start = Instant::now();
            let mut transfer = None;
            let mut dispatch_ms = None;
            let mut ranks = None;
            let sorted = match arm {
                "cpu" => canonicalize_and_sort(&mesh),
                "cpu_index" => cpu_index(&mesh),
                _ => {
                    let (words, report) = batch.execute(arm == "full", arm == "resident");
                    dispatch_ms = Some(ms(start));
                    transfer = Some(report);
                    let sorted = unpack(&mesh, &words);
                    ranks = Some(words);
                    sorted
                }
            };
            let group_ms = ms(start);
            let encode_start = Instant::now();
            let payload = encode(&mesh, &sorted);
            let encode_ms = ms(encode_start);
            let zstd_start = Instant::now();
            let frames = compress(&payload.chunks);
            let zstd_ms = ms(zstd_start);
            let total_ms = ms(start);
            if let Some(words) = ranks {
                check_ranks(&mesh, &words);
            }
            assert!(sorted == reference, "canonical mismatch: {name} {arm}");
            let frame_bytes = oracle.verify(raw, &payload, &frames);
            let identity = (frame_bytes, payload.geom_hash, payload.cells);
            assert_eq!(*metadata.get_or_insert(identity), identity);
            rows.push(json!({
                "arm": arm, "round": round, "transfer": transfer,
                "dispatch_ms": dispatch_ms, "group_ms": group_ms,
                "encode_ms": encode_ms, "zstd_ms": zstd_ms, "total_ms": total_ms,
            }));
        }
    }
    let (frame_bytes, geom_hash, cells) = metadata.unwrap();
    json!({
        "name": name, "triangles": mesh.triangle_count(), "input_bytes": raw.len(),
        "input_blake3": Hash::of_bytes(raw), "geometry": geom_hash,
        "frame_bytes": frame_bytes, "cells": cells, "batch_setup_ms": setup_ms,
        "verified_trials": rows.len(), "trials": rows,
    })
}

pub fn shuffled_mesh(raw: &[u8]) -> Vec<u8> {
    let mut mesh = parse_binary_stl(raw).unwrap();
    let mut state = 777u64;
    for i in (1..mesh.triangle_count()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let j = state as usize % (i + 1);
        mesh.vertices.swap(i, j);
        mesh.normals.swap(i, j);
        mesh.attrs.swap(i, j);
    }
    mesh.to_bytes()
}

pub fn run() {
    let paths: Vec<_> = std::env::args().skip(1).collect();
    let stream = paths == ["--stream"] || paths == ["--software-stream-check"];
    let software = paths == ["--software-check"] || paths == ["--software-stream-check"];
    let check = software || paths == ["--check"];
    let start = Instant::now();
    let gpu = Gpu::open(software);
    let setup_ms = ms(start);
    let start = Instant::now();
    preflight(&gpu);
    let preflight_ms = ms(start);
    let mut results = Vec::new();
    if stream {
        results.push(crate::stream::measure(&gpu, software));
    } else if check {
        let wing = generate_parametric_wing_stl(1500., 300., 14., 47, 54, false);
        results.push(trial(&gpu, "smoke", &wing, 1));
    } else {
        for path in paths {
            let raw = std::fs::read(&path).unwrap();
            let name = std::path::Path::new(&path)
                .file_name()
                .unwrap()
                .to_str()
                .unwrap();
            results.push(trial(&gpu, name, &raw, 5));
        }
        let wing = generate_parametric_wing_stl(1500., 300., 14., 511, 320, false);
        let shuffled = shuffled_mesh(&wing);
        results.push(trial(&gpu, "wing", &wing, 5));
        results.push(trial(&gpu, "wing-shuffled", &shuffled, 5));
        let last = results.len() - 1;
        assert_eq!(results[last]["geometry"], results[last - 1]["geometry"]);
    }
    let report = json!({
        "schema": if stream { "talos.gpu-stream.v1" } else { "talos.gpu-grouping.v1" },
        "check_only": check,
        "gpu": gpu.info.name, "driver": gpu.info.driver_info,
        "device": format!("{:?}", gpu.info.device_type),
        "backend": format!("{:?}", gpu.info.backend),
        "threads": rayon::current_num_threads(), "setup_ms": setup_ms,
        "preflight_ms": preflight_ms, "results": results,
    });
    println!("{report}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_ties_and_codec() {
        for n in [1, 256, 257, 32771] {
            let mesh = edges(n);
            let sorted = cpu_index(&mesh);
            assert!(sorted == canonicalize_and_sort(&mesh));
            let payload = encode(&mesh, &sorted);
            let frames = compress(&payload.chunks);
            Oracle::new(&mesh).verify(&mesh.to_bytes(), &payload, &frames);
        }
    }

    #[test]
    fn shuffled_geometry() {
        let raw = generate_parametric_wing_stl(1400., 250., 16., 50, 80, false);
        let mesh = parse_binary_stl(&shuffled_mesh(&raw)).unwrap();
        let sorted = cpu_index(&mesh);
        assert!(sorted == canonicalize_and_sort(&mesh));
        let payload = encode(&mesh, &sorted);
        let frames = compress(&payload.chunks);
        Oracle::new(&mesh).verify(&mesh.to_bytes(), &payload, &frames);
    }
}
