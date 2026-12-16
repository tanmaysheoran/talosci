//! Byte-exact OpenFOAM topology delta (faces, owner, neighbour).
//!
//! Version 1 stores baseline and output identities, raw OpenFOAM framing, three
//! delta/shuffled maps and blocks of polygon codes/literals and incidence residuals.
//! Matching is only an encoder prediction; reconstruction never runs a search.

#[path = "polymesh_connectivity/cell_match.rs"]
#[allow(dead_code)]
mod cell_match;
#[path = "polymesh_delta/container.rs"]
mod container;
#[path = "polymesh_connectivity/face_match.rs"]
mod face_match;
#[path = "polymesh_connectivity/foam.rs"]
mod foam;
#[path = "polymesh_delta/payload.rs"]
mod payload;
#[path = "polymesh_connectivity/precision.rs"]
#[allow(dead_code)]
mod precision;
#[cfg(all(test, target_os = "linux"))]
#[path = "polymesh_delta/tests.rs"]
mod tests;

use std::env;
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use container::{Identity, Layout, Pack, Reader, Unpack, Writer, BASE_FILES, MAGIC, OUTPUT_FILES};
use foam::{bad, mmap, word_at, Bits, Mesh, Result, NONE};
use payload::Predictors;

fn containing_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn require_absent(path: &Path) -> Result<()> {
    match path.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} already exists", path.display()),
        )),
    }
}

fn identities<const N: usize>(dir: &Path, paths: [&str; N]) -> Result<[Identity; N]> {
    let result = paths
        .into_iter()
        .map(|name| Identity::of(&dir.join(name)))
        .collect::<Result<Vec<_>>>()?;
    Ok(result
        .try_into()
        .ok()
        .expect("identity count equals path count"))
}

fn invert(map: &[u32], baseline_len: usize, name: &str) -> Result<Vec<u32>> {
    let mut inverse = vec![NONE; baseline_len];
    for (label, &old) in map.iter().enumerate() {
        if old == NONE {
            continue;
        }
        let value = inverse
            .get_mut(old as usize)
            .filter(|value| **value == NONE)
            .ok_or_else(|| bad(format!("invalid or reused baseline {name} {old}")))?;
        *value = label as u32;
    }
    Ok(inverse)
}

fn validate_faces(map: &[u32], baseline_len: usize) -> Result<()> {
    let mut seen = Bits::new(baseline_len);
    for &old in map {
        if old != NONE && (old as usize >= baseline_len || seen.insert(old as usize)) {
            return Err(bad(format!("invalid or reused baseline face {old}")));
        }
    }
    Ok(())
}

fn encode(
    base_dir: &Path,
    target_dir: &Path,
    map: &Path,
    patch: &Path,
    scratch: &Path,
) -> Result<()> {
    require_absent(patch)?;
    let start = Instant::now();
    let mut base = Mesh::open(base_dir)?;
    let mut target = Mesh::open(target_dir)?;
    let (vertex_map, vertex_matches, _) = foam::vertex_map(map, base.n_points, target.n_points)?;
    let base_id = identities(base_dir, BASE_FILES)?;
    let target_id = identities(target_dir, OUTPUT_FILES)?;
    let layout = Layout::of(&target);
    eprintln!(
        "topology inputs, vertex map validation and BLAKE3: {:.2}s",
        start.elapsed().as_secs_f64()
    );

    let stage = Instant::now();
    let face_map = face_match::match_face_ids(&base, &target, &vertex_map, scratch)?;
    let mut retained_faces = 0;
    for &label in &face_map {
        retained_faces += usize::from(label != NONE);
    }
    let (cell_map, cell_stats) =
        cell_match::match_cell_ids(&base.incidence, &target.incidence, &face_map);
    let cell_inverse = invert(&cell_map, base.incidence.degree.len(), "cell")?;
    drop(std::mem::take(&mut base.incidence.degree));
    drop(std::mem::take(&mut target.incidence.degree));
    eprintln!(
        "topology predictors: vertices={vertex_matches}/{} faces={retained_faces}/{} cells={}/{}; {:.2}s",
        layout.points, layout.faces, cell_stats.matched, layout.cells, stage.elapsed().as_secs_f64()
    );

    let stage = Instant::now();
    let [face_head, face_between, face_tail] = target.faces.framing();
    let [[owner_head, owner_tail], [neighbour_head, neighbour_tail]] =
        target.incidence.label_framing();
    let framing = [
        face_head,
        face_between,
        face_tail,
        owner_head,
        owner_tail,
        neighbour_head,
        neighbour_tail,
    ];
    layout.verify_file_lengths(&framing, &target_id)?;
    let mut temp = tempfile::NamedTempFile::new_in(containing_dir(patch))?;
    let mut out = Writer::new(BufWriter::with_capacity(1 << 20, temp.as_file_mut()));
    out.raw(MAGIC)?;
    for identity in base_id.iter().chain(&target_id) {
        identity.write(&mut out)?;
    }
    layout.write(&mut out)?;
    for bytes in framing {
        out.blob(bytes)?;
    }
    let mut pack = Pack::new()?;
    let vertex_bytes = pack.map(
        &mut out,
        (0..layout.points).map(|i| word_at(&vertex_map, i)),
    )?;
    let face_map_bytes = pack.map(&mut out, face_map.iter().copied())?;
    let cell_map_bytes = pack.map(&mut out, cell_map.into_iter())?;
    eprintln!(
        "topology map encoding: {:.2}s",
        stage.elapsed().as_secs_f64()
    );

    let stage = Instant::now();
    let predict = Predictors {
        base: &base,
        face_map: &face_map,
        cell_inverse: &cell_inverse,
    };
    let size = payload::encode(&mut out, &mut pack, &predict, &target, &vertex_map)?;
    let total = out.finish()?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(patch).map_err(|error| error.error)?;
    let overhead = total
        - vertex_bytes
        - face_map_bytes
        - cell_map_bytes
        - size.faces
        - size.owner
        - size.neighbour;
    eprintln!(
        "topology patch bytes: total={total} vertex_map={vertex_bytes} face_map={face_map_bytes} \
         cell_map={cell_map_bytes} faces={} owner={} neighbour={} overhead={overhead}",
        size.faces, size.owner, size.neighbour
    );
    eprintln!(
        "topology payload encoding and publication: {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    eprintln!(
        "topology encode total: {:.2}s",
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

#[cfg(target_os = "linux")]
fn publish_dir(staged: &Path, output: &Path) -> Result<()> {
    use std::ffi::{c_char, c_int, c_uint, CString};
    use std::os::unix::ffi::OsStrExt;

    extern "C" {
        fn renameat2(
            old_dir: c_int,
            old: *const c_char,
            new_dir: c_int,
            new: *const c_char,
            flags: c_uint,
        ) -> c_int;
    }
    const AT_FDCWD: c_int = -100;
    const RENAME_NOREPLACE: c_uint = 1;
    let staged = CString::new(staged.as_os_str().as_bytes())?;
    let output = CString::new(output.as_os_str().as_bytes())?;
    // Both pointers refer to live null-terminated paths. The no-replace flag keeps publication
    // atomic even if another process creates the destination after require_absent().
    if unsafe {
        renameat2(
            AT_FDCWD,
            staged.as_ptr(),
            AT_FDCWD,
            output.as_ptr(),
            RENAME_NOREPLACE,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn publish_dir(_staged: &Path, _output: &Path) -> Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "the topology decoder requires Linux atomic no-replace directory publication",
    ))
}

fn decode(base_dir: &Path, patch: &Path, output: &Path) -> Result<()> {
    require_absent(output)?;
    if !cfg!(target_os = "linux") {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "topology decoding requires Linux",
        ));
    }
    let start = Instant::now();
    let bytes = mmap(patch)?;
    let mut input = Reader::verified(&bytes)?;
    for name in BASE_FILES {
        Identity::read(&mut input)?.verify(&base_dir.join(name))?;
    }
    let target_id = [
        Identity::read(&mut input)?,
        Identity::read(&mut input)?,
        Identity::read(&mut input)?,
    ];
    let layout = Layout::read(&mut input)?;
    let mut framing = [&[][..]; 7];
    for bytes in &mut framing {
        *bytes = input.blob()?;
    }
    layout.verify_file_lengths(&framing, &target_id)?;
    let mut base = Mesh::open(base_dir)?;
    let base_cells = base.incidence.degree.len();
    drop(std::mem::take(&mut base.incidence.degree));
    eprintln!(
        "topology patch and baseline validation: {:.2}s",
        start.elapsed().as_secs_f64()
    );

    let stage = Instant::now();
    let mut unpack = Unpack::new()?;
    let vertex_inverse = invert(
        &unpack.map(&mut input, layout.points)?,
        base.n_points,
        "vertex",
    )?;
    let face_map = unpack.map(&mut input, layout.faces)?;
    validate_faces(&face_map, base.faces.len())?;
    let cell_inverse = invert(&unpack.map(&mut input, layout.cells)?, base_cells, "cell")?;
    let predict = Predictors {
        base: &base,
        face_map: &face_map,
        cell_inverse: &cell_inverse,
    };
    eprintln!(
        "topology map decoding: {:.2}s",
        stage.elapsed().as_secs_f64()
    );

    let stage = Instant::now();
    let staged = tempfile::Builder::new()
        .prefix("polymesh-delta-")
        .tempdir_in(containing_dir(output))?;
    payload::decode(
        &mut input,
        &mut unpack,
        &predict,
        &layout,
        &vertex_inverse,
        &framing,
        staged.path(),
    )?;
    eprintln!(
        "topology payload reconstruction: {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    let stage = Instant::now();
    for (name, identity) in OUTPUT_FILES.into_iter().zip(target_id) {
        identity.verify(&staged.path().join(name))?;
    }
    publish_dir(staged.path(), output)?;
    eprintln!(
        "verifying and publishing topology output: {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    eprintln!(
        "topology decode total: {:.2}s",
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [cmd, base, target, map, patch] if cmd == "encode" => {
            let scratch = env::var_os("TMPDIR").map(PathBuf::from)
                .ok_or_else(|| bad("encode requires TMPDIR set to a disk-backed scratch directory"))?;
            encode(Path::new(base), Path::new(target), Path::new(map), Path::new(patch), &scratch)
        }
        [cmd, base, patch, out] if cmd == "decode" => {
            decode(Path::new(base), Path::new(patch), Path::new(out))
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
