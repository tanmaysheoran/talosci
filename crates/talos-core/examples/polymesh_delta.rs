//! Command-line driver for the library's byte-exact OpenFOAM topology delta.

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use talos_core::polymesh::{
    decode_topology_with_report, encode_topology_with_report,
    foam::{bad, Result},
};

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let report = |message: &str| eprintln!("{message}");
    match args.as_slice() {
        [cmd, base, target, map, patch] if cmd == "encode" => {
            let scratch = env::var_os("TMPDIR").map(PathBuf::from)
                .ok_or_else(|| bad("encode requires TMPDIR set to a disk-backed scratch directory"))?;
            encode_topology_with_report(
                Path::new(base), Path::new(target), Path::new(map), Path::new(patch), &scratch, &report,
            )
        }
        [cmd, base, patch, out] if cmd == "decode" => {
            decode_topology_with_report(Path::new(base), Path::new(patch), Path::new(out), &report)
        }
        _ => Err(bad(
            "usage: polymesh_delta encode BASE_POLYMESH_DIR TARGET_POLYMESH_DIR TARGET_TO_BASE_MAP PATCH_FILE\n       \
             polymesh_delta decode BASE_POLYMESH_DIR PATCH_FILE NEW_OUTPUT_DIR",
        )),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("polymesh_delta: {error}");
            ExitCode::FAILURE
        }
    }
}
