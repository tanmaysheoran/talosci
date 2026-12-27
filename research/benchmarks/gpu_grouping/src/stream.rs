use std::sync::mpsc::sync_channel;
use std::time::Instant;

use serde_json::{json, Value};
use talos_core::cas::Hash;
use talos_core::mesh::canon::{canonicalize_and_sort, CanonicalTriangle};
use talos_core::mesh::generate_parametric_wing_stl;
use talos_core::mesh::stl::{parse_binary_stl, BinaryStl};

use crate::codec::{compress, encode, Oracle, Payload};
use crate::device::{Batch, Gpu, Transfer};
use crate::grouping::{check_ranks, cpu_index, unpack};

struct Input {
    mesh: BinaryStl,
    raw: Vec<u8>,
    oracle: Oracle,
    reference: Vec<CanonicalTriangle>,
}

impl Input {
    fn wing(angle: f32, small: bool) -> Self {
        let (span, chord) = if small { (23, 20) } else { (511, 320) };
        let raw = generate_parametric_wing_stl(1500., 300., angle, span, chord, false);
        let mesh = parse_binary_stl(&raw).unwrap();
        Self {
            raw,
            oracle: Oracle::new(&mesh),
            reference: canonicalize_and_sort(&mesh),
            mesh,
        }
    }
}

struct Dispatch {
    words: Vec<u32>,
    transfer: Transfer,
    elapsed_ms: f64,
}

fn dispatch<'a>(batch: &mut Batch<'a>, input: &'a Input) -> Dispatch {
    let start = Instant::now();
    batch.replace_input(&input.mesh);
    let (words, transfer) = batch.execute(false, false);
    Dispatch {
        words,
        transfer,
        elapsed_ms: start.elapsed().as_secs_f64() * 1e3,
    }
}

struct Output {
    sorted: Vec<CanonicalTriangle>,
    payload: Payload,
    frames: Vec<Option<Vec<u8>>>,
    dispatch: Option<Dispatch>,
    wait_ms: f64,
}

fn finish(input: &Input, arm: &str, dispatch: Option<Dispatch>, wait_ms: f64) -> Output {
    let sorted = match &dispatch {
        Some(result) => unpack(&input.mesh, &result.words),
        None if arm == "cpu" => canonicalize_and_sort(&input.mesh),
        None if arm == "cpu_index" => cpu_index(&input.mesh),
        None => unreachable!(),
    };
    let payload = encode(&input.mesh, &sorted);
    let frames = compress(&payload.chunks);
    Output {
        sorted,
        payload,
        frames,
        dispatch,
        wait_ms,
    }
}

fn verify(input: &Input, output: Output) -> Value {
    assert!(output.sorted == input.reference);
    let bytes = input
        .oracle
        .verify(&input.raw, &output.payload, &output.frames);
    let gpu = output.dispatch.map(|result| {
        check_ranks(&input.mesh, &result.words);
        let count = input.mesh.triangle_count() as u64;
        assert_eq!(result.transfer.up_bytes, 36 * count);
        assert_eq!(result.transfer.down_bytes, 4 * count);
        json!({
            "transfer": result.transfer, "dispatch_ms": result.elapsed_ms,
            "wait_ms": output.wait_ms,
        })
    });
    json!({"frame_bytes": bytes, "geometry": output.payload.geom_hash, "gpu": gpu})
}

fn run<'a>(inputs: &'a [Input], batch: &mut Batch<'a>, arm: &str, round: usize) -> Value {
    let start = Instant::now();
    let mut outputs = Vec::with_capacity(inputs.len());
    if arm == "overlap" {
        std::thread::scope(|scope| {
            let (send, receive) = sync_channel(0);
            scope.spawn(move || {
                for input in inputs {
                    send.send(dispatch(batch, input)).unwrap();
                }
            });
            for input in inputs {
                let wait = Instant::now();
                let result = receive.recv().unwrap();
                let wait_ms = wait.elapsed().as_secs_f64() * 1e3;
                outputs.push(finish(input, arm, Some(result), wait_ms));
            }
        });
    } else {
        for input in inputs {
            let result = (arm == "compact").then(|| dispatch(batch, input));
            let wait_ms = result.as_ref().map_or(0., |d| d.elapsed_ms);
            outputs.push(finish(input, arm, result, wait_ms));
        }
    }
    let total_ms = start.elapsed().as_secs_f64() * 1e3;
    let meshes: Vec<_> = inputs
        .iter()
        .zip(outputs)
        .map(|(input, output)| verify(input, output))
        .collect();
    json!({"arm": arm, "round": round, "total_ms": total_ms, "meshes": meshes})
}

pub fn measure(gpu: &Gpu, small: bool) -> Value {
    let angles = [10., 12., 14., 16.];
    let inputs = angles.map(|angle| Input::wing(angle, small));
    let mut batch = Batch::new(gpu, &inputs[0].mesh);
    let mut arms = ["cpu", "cpu_index", "compact", "overlap"];
    let mut trials = Vec::new();
    for round in 0..=if small { 1 } else { arms.len() } {
        for arm in arms {
            trials.push(run(&inputs, &mut batch, arm, round));
        }
        arms.rotate_left(1);
    }
    json!({
        "name": "wing-series", "triangles_each": inputs[0].mesh.triangle_count(),
        "flap_degrees": angles, "trials": trials, "verified_trials": trials.len(),
        "input_blake3": inputs.each_ref().map(|input| Hash::of_bytes(&input.raw)),
    })
}
