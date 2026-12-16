//! Native point-delta benchmark entry point. Inputs must be immutable during a run.

use std::env;
use std::io;
use std::path::Path;
use std::time::Instant;
use talos_core::polymesh::points;

fn main() -> io::Result<()> {
    let start = Instant::now();
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [command, base, target, patch, pairing, scratch] if command == "encode" => {
            points::encode(
                Path::new(base), Path::new(target), Path::new(patch),
                Path::new(pairing), Path::new(scratch),
            )?;
        }
        [command, base, patch, output] if command == "decode" => {
            points::decode(Path::new(base), Path::new(patch), Path::new(output))?;
        }
        _ => return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: polymesh_points encode BASE TARGET PATCH PAIRING SCRATCH | decode BASE PATCH OUTPUT",
        )),
    }
    println!("Elapsed: {:.2} s", start.elapsed().as_secs_f64());
    Ok(())
}
