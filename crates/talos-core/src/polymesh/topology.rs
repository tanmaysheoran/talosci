//! Byte-exact OpenFOAM topology delta (faces, owner, neighbour).
//!
//! Version 1 stores baseline and output identities, raw OpenFOAM framing, three
//! delta/shuffled maps and blocks of polygon codes/literals and incidence residuals.
//! Matching is only an encoder prediction; reconstruction never runs a search.

#[cfg(all(test, any(target_os = "linux", target_os = "macos", windows)))]
#[path = "tests.rs"]
mod tests;

use std::io::{self, BufWriter};
use std::path::Path;
use std::time::Instant;

use super::container::{
    Identity, Layout, Pack, Reader, Unpack, Writer, BASE_FILES, MAGIC, OUTPUT_FILES,
};
use super::foam::{self, bad, mmap, word_at, Bits, Mesh, Result, NONE};
use super::payload::{self, Predictors};
use super::{cell_match, face_match};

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

/// Encode `faces`, `owner` and `neighbour` under an injective little-endian vertex pairing.
/// `scratch` must be an existing disk-backed directory.
pub fn encode_topology(
    base_dir: &Path,
    target_dir: &Path,
    pairing: &Path,
    patch: &Path,
    scratch: &Path,
) -> Result<()> {
    encode(base_dir, target_dir, pairing, patch, scratch, None)
}

/// Encode with human-readable benchmark progress messages.
#[doc(hidden)]
pub fn encode_topology_with_report(
    base_dir: &Path,
    target_dir: &Path,
    pairing: &Path,
    patch: &Path,
    scratch: &Path,
    report: &dyn Fn(&str),
) -> Result<()> {
    encode(base_dir, target_dir, pairing, patch, scratch, Some(report))
}

fn encode(
    base_dir: &Path,
    target_dir: &Path,
    pairing: &Path,
    patch: &Path,
    scratch: &Path,
    report: Option<&dyn Fn(&str)>,
) -> Result<()> {
    require_absent(patch)?;
    let start = Instant::now();
    let mut base = Mesh::open(base_dir)?;
    let mut target = Mesh::open(target_dir)?;
    let (vertex_map, vertex_matches, _) =
        foam::vertex_map(pairing, base.n_points, target.n_points)?;
    let base_id = identities(base_dir, BASE_FILES)?;
    let target_id = identities(target_dir, OUTPUT_FILES)?;
    let layout = Layout::of(&target);
    progress!(
        report,
        "topology inputs, vertex map validation and BLAKE3: {:.2}s",
        start.elapsed().as_secs_f64()
    );

    let stage = Instant::now();
    let face_map = face_match::match_face_ids(&base, &target, &vertex_map, scratch, report)?;
    let (cell_map, cell_stats) =
        cell_match::match_cell_ids(&base.incidence, &target.incidence, &face_map);
    let cell_inverse = invert(&cell_map, base.incidence.degree.len(), "cell")?;
    drop(std::mem::take(&mut base.incidence.degree));
    drop(std::mem::take(&mut target.incidence.degree));
    progress!(
        report,
        "topology predictors: vertices={vertex_matches}/{} faces={}/{} cells={}/{}; {:.2}s",
        layout.points,
        face_map.iter().filter(|&&label| label != NONE).count(),
        layout.faces,
        cell_stats.matched,
        layout.cells,
        stage.elapsed().as_secs_f64()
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
    progress!(
        report,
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
    progress!(
        report,
        "topology patch bytes: total={total} vertex_map={vertex_bytes} face_map={face_map_bytes} \
         cell_map={cell_map_bytes} faces={} owner={} neighbour={} overhead={overhead}",
        size.faces,
        size.owner,
        size.neighbour
    );
    progress!(
        report,
        "topology payload encoding and publication: {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    progress!(
        report,
        "topology encode total: {:.2}s",
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn publish_dir(staged: &Path, output: &Path) -> Result<()> {
    use std::ffi::{c_char, c_int, c_uint, CString};
    use std::os::unix::ffi::OsStrExt;

    #[cfg(target_os = "linux")]
    extern "C" {
        fn renameat2(
            old_dir: c_int,
            old: *const c_char,
            new_dir: c_int,
            new: *const c_char,
            flags: c_uint,
        ) -> c_int;
    }
    #[cfg(target_os = "macos")]
    extern "C" {
        fn renamex_np(old: *const c_char, new: *const c_char, flags: c_uint) -> c_int;
    }

    let staged = CString::new(staged.as_os_str().as_bytes())?;
    let output = CString::new(output.as_os_str().as_bytes())?;
    // Both pointers refer to live NUL-terminated paths. Always use an exclusive rename:
    // another process may have created the destination after the initial existence check.
    #[cfg(target_os = "linux")]
    let status = unsafe {
        const AT_FDCWD: c_int = -100;
        const RENAME_NOREPLACE: c_uint = 1;
        renameat2(
            AT_FDCWD,
            staged.as_ptr(),
            AT_FDCWD,
            output.as_ptr(),
            RENAME_NOREPLACE,
        )
    };
    #[cfg(target_os = "macos")]
    let status = unsafe {
        const RENAME_EXCL: c_uint = 0x0000_0004;
        renamex_np(staged.as_ptr(), output.as_ptr(), RENAME_EXCL)
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
fn publish_dir(staged: &Path, output: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(old: *const u16, new: *const u16, flags: u32) -> i32;
    }

    fn wide_path(path: &Path) -> Result<Vec<u16>> {
        let mut path: Vec<_> = path.as_os_str().encode_wide().collect();
        if path.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path contains NUL",
            ));
        }
        path.push(0);
        Ok(path)
    }

    let staged = wide_path(staged)?;
    let output = wide_path(output)?;
    // Both paths are NUL-terminated. The staging directory is a sibling of the
    // destination, so neither replacement nor a cross-volume copy is needed.
    if unsafe { MoveFileExW(staged.as_ptr(), output.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn publish_dir(_staged: &Path, _output: &Path) -> Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "atomic no-replace publication is not supported on this platform",
    ))
}

/// Verify and decode a topology patch to a new directory containing exactly three files.
pub fn decode_topology(base_dir: &Path, patch: &Path, output: &Path) -> Result<()> {
    decode(base_dir, patch, output, None)
}

/// Decode with human-readable benchmark progress messages.
#[doc(hidden)]
pub fn decode_topology_with_report(
    base_dir: &Path,
    patch: &Path,
    output: &Path,
    report: &dyn Fn(&str),
) -> Result<()> {
    decode(base_dir, patch, output, Some(report))
}

fn decode(
    base_dir: &Path,
    patch: &Path,
    output: &Path,
    report: Option<&dyn Fn(&str)>,
) -> Result<()> {
    require_absent(output)?;
    if !cfg!(any(target_os = "linux", target_os = "macos", windows)) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "atomic no-replace publication is not supported on this platform",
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
    let base = Mesh::open_for_decode(base_dir)?;
    let base_cells = base.incidence.cell_count();
    progress!(
        report,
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
    progress!(
        report,
        "topology map decoding: {:.2}s",
        stage.elapsed().as_secs_f64()
    );

    let stage = Instant::now();
    let staged = tempfile::Builder::new()
        .prefix("polymesh-delta-")
        .tempdir_in(containing_dir(output))?;
    let [owner, neighbour] = payload::decode(
        &mut input,
        &mut unpack,
        &predict,
        &layout,
        &vertex_inverse,
        &framing,
        staged.path(),
    )?;
    progress!(
        report,
        "topology payload reconstruction: {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    let stage = Instant::now();
    let [expected_faces, expected_owner, expected_neighbour] = target_id;
    expected_faces.verify(&staged.path().join("faces"))?;
    expected_owner.verify_measured(owner, &staged.path().join("owner"))?;
    expected_neighbour.verify_measured(neighbour, &staged.path().join("neighbour"))?;
    publish_dir(staged.path(), output)?;
    progress!(
        report,
        "verifying and publishing topology output: {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    progress!(
        report,
        "topology decode total: {:.2}s",
        start.elapsed().as_secs_f64()
    );
    Ok(())
}
