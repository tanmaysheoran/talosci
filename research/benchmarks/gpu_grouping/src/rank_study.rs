use std::path::Path;
use std::time::Instant;

use serde_json::{json, Value};
use talos_core::cas::Hash;
use talos_core::mesh::canon::canonicalize_and_sort;
use talos_core::mesh::generate_parametric_wing_stl;
use talos_core::mesh::normals::choose_best_predictor;
use talos_core::mesh::segment::segment_into_cells;
use talos_core::mesh::stl::{parse_binary_stl, BinaryStl};

use crate::codec::{compress, encode, Oracle};
use crate::grouping::cpu_index;
use crate::history::History;
use crate::pipeline::{edges, shuffled_mesh};
use crate::rank_cells::View;
use crate::rank_vulkan::Vulkan;
use crate::ranked::{Cuda, Ranks};

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1e3
}

fn check(mesh: &BinaryStl, ranks: Ranks) {
    let sorted = canonicalize_and_sort(mesh);
    ranks.verify(&sorted);
    let view = View::Ranked(&ranks);
    assert_eq!(view.ranges(sorted.len()), segment_into_cells(&sorted));
    let payload = view.encode(mesh, choose_best_predictor(mesh));
    let frames = compress(&payload.chunks);
    Oracle::new(mesh).verify(&mesh.to_bytes(), &payload, &frames);
}

fn study(cuda: &Cuda, vk: &Vulkan, name: &str, raw: &[u8], history: Option<&mut History>) -> Value {
    let input = parse_binary_stl(raw).unwrap();
    let oracle = Oracle::new(&input);
    let reference = canonicalize_and_sort(&input);
    let expected = segment_into_cells(&reference);
    let mut trials = Vec::new();
    let mut methods = [
        "cpu",
        "cuda",
        "cpu_index",
        "cpu_scatter",
        "vulkan",
        "cpu_rank",
    ];
    let mut metadata = None;
    let mut verified = None;
    for round in 0..=methods.len() {
        for method in methods {
            let start = Instant::now();
            let parsed = history.is_some().then(|| parse_binary_stl(raw).unwrap());
            let mesh = parsed.as_ref().unwrap_or(&input);
            let parse_ms = if history.is_some() { ms(start) } else { 0. };
            let mut ordered = None;
            let mut ranked = None;
            let mut transfer = None;
            let mut predictor = None;
            match method {
                "cuda" | "vulkan" => {
                    let ((ranks, times), normal) = std::thread::scope(|scope| {
                        let prediction = scope.spawn(|| choose_best_predictor(mesh));
                        let result = if method == "cuda" {
                            cuda.compute(mesh)
                        } else {
                            vk.compute(mesh)
                        };
                        (result, prediction.join().unwrap())
                    });
                    transfer = Some(json!({
                        "up_bytes": mesh.triangle_count() * 36,
                        "down_bytes": 12 * (mesh.triangle_count() + ranks.vertices.len()) + 4,
                        "upload_ms": times[0], "vertices_ms": times[1],
                        "triangles_ms": times[2], "readback_ms": times[3],
                    }));
                    ranked = Some(ranks);
                    predictor = Some(normal);
                }
                "cpu_rank" => ranked = Some(Ranks::cpu(mesh)),
                "cpu_index" => ordered = Some(cpu_index(mesh)),
                _ => ordered = Some(canonicalize_and_sort(mesh)),
            }
            let rank_ms = ms(start) - parse_ms;
            let view = match &ranked {
                Some(ranks) => View::Ranked(ranks),
                None => View::Direct(ordered.as_ref().unwrap()),
            };
            let encode_start = Instant::now();
            let payload = if matches!(method, "cpu" | "cpu_index") {
                encode(mesh, ordered.as_ref().unwrap())
            } else {
                view.encode(
                    mesh,
                    predictor.unwrap_or_else(|| choose_best_predictor(mesh)),
                )
            };
            let encode_ms = ms(encode_start);
            let store_start = Instant::now();
            let revision = history.as_ref().map(|store| store.stage(&payload.chunks));
            let frames = history.is_none().then(|| compress(&payload.chunks));
            let store_ms = ms(store_start);
            let total_ms = ms(start);
            let frames = if let Some(revision) = revision {
                let frames = history.as_ref().unwrap().frames(&revision, &payload.chunks);
                if let Some(first) = &verified {
                    assert!(first == &revision);
                } else {
                    verified = Some(revision);
                }
                frames
            } else {
                frames.unwrap()
            };
            if let Some(ranks) = &ranked {
                ranks.verify(&reference);
            } else {
                assert!(ordered.as_ref().unwrap() == &reference);
            }
            assert_eq!(view.ranges(reference.len()), expected);
            let size = oracle.verify(raw, &payload, &frames);
            let identity = (size, payload.geom_hash);
            assert_eq!(*metadata.get_or_insert(identity), identity);
            let mut trial = json!({
                "arm": method, "round": round, "transfer": transfer,
                "unique": ranked.as_ref().map(|r| r.vertices.len()),
                "rank_ms": rank_ms, "encode_ms": encode_ms, "total_ms": total_ms,
            });
            if history.is_some() {
                trial["parse_ms"] = json!(parse_ms);
                trial["store_ms"] = json!(store_ms);
            } else {
                trial["zstd_ms"] = json!(store_ms);
            }
            trials.push(trial);
        }
        methods.rotate_left(1);
    }
    let (size, hash) = metadata.unwrap();
    let mut case = json!({
        "name": name, "input_blake3": Hash::of_bytes(raw), "triangles": reference.len(),
        "geometry": hash, "cells": expected.len(), "frame_bytes": size,
        "verified_trials": trials.len(), "trials": trials,
    });
    if let Some(store) = history {
        case["input_bytes"] = json!(raw.len());
        case["storage"] = store.advance(verified.unwrap(), expected.len());
    }
    case
}

fn histories(cuda: &Cuda, vk: &Vulkan, directories: impl Iterator<Item = String>) -> Vec<Value> {
    let mut results = Vec::new();
    for dir in directories {
        let dir = Path::new(&dir);
        let series = dir.file_name().unwrap().to_str().unwrap();
        let mut store = History::default();
        let mut paths: Vec<_> = dir
            .read_dir()
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("stl")))
            .collect();
        paths.sort();
        assert!(paths.len() >= 2);
        for path in paths {
            let raw = std::fs::read(&path).unwrap();
            let name = path.file_stem().unwrap().to_str().unwrap();
            let mut case = study(cuda, vk, name, &raw, Some(&mut store));
            case["series"] = json!(series);
            results.push(case);
        }
    }
    let mut store = History::default();
    for name in ["10", "12", "14", "16", "shuffle", "revert"] {
        let angle = match name {
            "shuffle" => 16.,
            "revert" => 10.,
            _ => name.parse().unwrap(),
        };
        let mut raw = generate_parametric_wing_stl(1500., 300., angle, 511, 320, false);
        if name == "shuffle" {
            raw = shuffled_mesh(&raw);
        }
        let mut case = study(cuda, vk, name, &raw, Some(&mut store));
        case["series"] = json!("wing");
        results.push(case);
    }
    results
}

pub fn run(history: bool) {
    let mut args = std::env::args().skip(2);
    let start = Instant::now();
    let library = args.next().unwrap();
    let software = library == "--software-check";
    let vk = Vulkan::open(software);
    let cuda = (!software).then(|| Cuda::open(Path::new(&library)));
    for n in [1, 257, 32771] {
        let mesh = edges(n);
        check(&mesh, vk.compute(&mesh).0);
        if let Some(cuda) = &cuda {
            check(&mesh, cuda.compute(&mesh).0);
        }
    }
    let raw = generate_parametric_wing_stl(1500., 300., 14., 95, 128, false);
    let mesh = parse_binary_stl(&shuffled_mesh(&raw)).unwrap();
    check(&mesh, vk.compute(&mesh).0);
    let Some(cuda) = cuda else {
        println!("Software Vulkan ranked cells verified");
        return;
    };
    check(&mesh, cuda.compute(&mesh).0);
    let setup_ms = ms(start);
    let mut controls = Vec::new();
    let results = if history {
        let (files, dirs): (Vec<_>, Vec<_>) = args.partition(|s| Path::new(s).is_file());
        for file in files {
            let raw = std::fs::read(&file).unwrap();
            let mut control = crate::history::raw_control(&raw);
            control["name"] = json!(Path::new(&file).file_name().unwrap().to_str().unwrap());
            controls.push(control);
        }
        histories(&cuda, &vk, dirs.into_iter())
    } else {
        let mut cases = Vec::new();
        for path in args {
            let raw = std::fs::read(&path).unwrap();
            let name = Path::new(&path).file_name().unwrap().to_str().unwrap();
            cases.push(study(&cuda, &vk, name, &raw, None));
        }
        let wing = generate_parametric_wing_stl(1500., 300., 14., 511, 320, false);
        cases.push(study(&cuda, &vk, "wing", &wing, None));
        cases.push(study(
            &cuda,
            &vk,
            "wing-shuffled",
            &shuffled_mesh(&wing),
            None,
        ));
        cases
    };
    let mut report = json!({
        "schema": if history { "talos.gpu-history.v1" } else { "talos.gpu-ranked.v1" },
        "setup_and_check_ms": setup_ms,
        "gpu": vk.gpu.info.name, "driver": vk.gpu.info.driver_info,
        "device": format!("{:?}", vk.gpu.info.device_type),
        "backend": format!("{:?}", vk.gpu.info.backend),
        "threads": rayon::current_num_threads(), "check_only": false, "results": results,
    });
    if history {
        report["raw_controls"] = json!(controls);
    }
    println!("{report}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranked_matches_original_cells() {
        for n in [1, 255, 257, 32771] {
            let mesh = edges(n);
            check(&mesh, Ranks::cpu(&mesh));
        }
        let raw = generate_parametric_wing_stl(1500., 300., 14., 95, 128, false);
        let mesh = parse_binary_stl(&shuffled_mesh(&raw)).unwrap();
        check(&mesh, Ranks::cpu(&mesh));
        let sorted = canonicalize_and_sort(&mesh);
        let payload = View::Direct(&sorted).encode(&mesh, choose_best_predictor(&mesh));
        let frames = compress(&payload.chunks);
        Oracle::new(&mesh).verify(&mesh.to_bytes(), &payload, &frames);
    }

    #[test]
    fn distinct_vertices_and_partial_bitmap_words() {
        let mut mesh = edges(4099);
        for (i, v) in mesh.vertices.iter_mut().flatten().enumerate() {
            *v = [i as u32, (i as u32).rotate_left(15), 0x80000000];
        }
        let ranks = Ranks::cpu(&mesh);
        assert_eq!(ranks.vertices.len(), mesh.vertices.len() * 3);
        check(&mesh, ranks);
    }

    #[test]
    fn history_restores_new_and_reused_frames() {
        let mut history = History::default();
        let initial = generate_parametric_wing_stl(1500., 300., 10., 95, 128, false);
        let edited = generate_parametric_wing_stl(1500., 300., 12., 95, 128, false);
        let shuffled = shuffled_mesh(&edited);
        for (index, raw) in [&initial, &edited, &shuffled, &initial]
            .into_iter()
            .enumerate()
        {
            let mesh = parse_binary_stl(raw).unwrap();
            let ranks = Ranks::cpu(&mesh);
            let payload = View::Ranked(&ranks).encode(&mesh, choose_best_predictor(&mesh));
            let revision = history.stage(&payload.chunks);
            let frames = history.frames(&revision, &payload.chunks);
            assert_eq!(frames, compress(&payload.chunks));
            Oracle::new(&mesh).verify(raw, &payload, &frames);
            let stats = history.advance(revision, payload.cells);
            if index >= 2 {
                assert_eq!(stats["reused_cells"], payload.cells);
            }
            assert_eq!(stats["added_bytes"] == 0, index == 3);
        }
    }
}
