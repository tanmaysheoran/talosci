//! Byte-exact OpenFOAM topology delta (faces, owner, neighbour).
//!
//! Version 1 stores baseline and output identities, raw OpenFOAM framing, three
//! delta/shuffled maps and blocks of polygon codes/literals and incidence residuals.
//! Matching is only an encoder prediction; reconstruction never runs a search.

#[cfg(all(test, any(target_os = "linux", target_os = "macos", windows)))]
#[path = "tests.rs"]
mod tests;

use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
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
    encode(base_dir, target_dir, pairing, patch, scratch, None, None)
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
    encode(
        base_dir,
        target_dir,
        pairing,
        patch,
        scratch,
        Some(report),
        None,
    )
}

pub(crate) fn encode(
    base_dir: &Path,
    target_dir: &Path,
    pairing: &Path,
    patch: &Path,
    scratch: &Path,
    report: Option<&dyn Fn(&str)>,
    gpu: Option<bool>,
) -> Result<()> {
    require_absent(patch)?;
    let start = Instant::now();
    let mut timing = super::profile::Timer::start();
    let mut base = Mesh::open(base_dir)?;
    let mut target = Mesh::open(target_dir)?;
    timing.lap("encode.open_meshes");
    let (vertex_map, vertex_matches, _) =
        foam::vertex_map(pairing, base.n_points, target.n_points)?;
    timing.lap("encode.vertex_check");
    let base_id = identities(base_dir, BASE_FILES)?;
    let target_id = identities(target_dir, OUTPUT_FILES)?;
    timing.lap("encode.input_hashes");
    let layout = Layout::of(&target);
    progress!(
        report,
        "topology inputs, vertex map validation and BLAKE3: {:.2}s",
        start.elapsed().as_secs_f64()
    );

    let stage = Instant::now();
    let (face_map, quad_codes) =
        face_match::match_face_ids(&base, &target, &vertex_map, scratch, report, gpu)?;
    timing.lap("encode.faces");
    let (cell_map, cell_stats) =
        cell_match::match_cell_ids(&base.incidence, &target.incidence, &face_map);
    timing.lap("encode.cells");
    let cell_inverse = invert(&cell_map, base.incidence.degree.len(), "cell")?;
    drop(std::mem::take(&mut base.incidence.degree));
    drop(std::mem::take(&mut target.incidence.degree));
    timing.lap("encode.cell_inverse");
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
    timing.lap("encode.vertex_map");
    let face_map_bytes = pack.map(&mut out, face_map.iter().copied())?;
    timing.lap("encode.face_map");
    let cell_map_bytes = pack.map(&mut out, cell_map.into_iter())?;
    timing.lap("encode.cell_map");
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
    let size = payload::encode(
        &mut out,
        &mut pack,
        &predict,
        &target,
        &vertex_map,
        quad_codes.as_deref(),
    )?;
    timing.lap("encode.payload");
    let total = out.finish()?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(patch).map_err(|error| error.error)?;
    timing.lap("encode.sync_publish");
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
    decode(base_dir, patch, output, None, None)
}

/// Decode with human-readable benchmark progress messages.
#[doc(hidden)]
pub fn decode_topology_with_report(
    base_dir: &Path,
    patch: &Path,
    output: &Path,
    report: &dyn Fn(&str),
) -> Result<()> {
    decode(base_dir, patch, output, Some(report), None)
}

pub(crate) fn decode(
    base_dir: &Path,
    patch: &Path,
    output: &Path,
    report: Option<&dyn Fn(&str)>,
    gpu: Option<bool>,
) -> Result<()> {
    require_absent(output)?;
    let start = Instant::now();
    let staged = tempfile::Builder::new()
        .prefix("polymesh-delta-")
        .tempdir_in(containing_dir(output))?;
    let ([faces, ..], outputs) = reconstruct(base_dir, patch, report, gpu, |label_start| {
        payload::create_files(staged.path(), label_start)
    })?;
    // Windows cannot rename a directory while files in it are open.
    drop(outputs);
    let stage = Instant::now();
    let mut timing = super::profile::Timer::start();
    faces.verify(&staged.path().join("faces"))?;
    publish_dir(staged.path(), output)?;
    timing.lap("decode.final_faces_hash_publish");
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

/// Compare one sequential stream without mapping the entire target alongside the
/// random-access base mesh. Each of the four streams uses at most 256 KiB.
struct Matching(io::Take<BufReader<File>>);

impl Matching {
    fn open(path: &Path, start: u64, len: u64) -> Result<Self> {
        let mut file = File::open(path)?;
        if start != 0 {
            file.seek(SeekFrom::Start(start))?;
        }
        Ok(Self(BufReader::with_capacity(256 * 1024, file).take(len)))
    }
}

impl Write for Matching {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        let original = self.0.fill_buf()?;
        let n = original.len().min(bytes.len());
        if (n == 0 && !bytes.is_empty()) || original[..n] != bytes[..n] {
            return Err(bad("decoded topology differs from the original target"));
        }
        self.0.consume(n);
        Ok(n)
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// Run the complete decoder against the original files in `target_dir` without storing its
/// output. The files and the patch must both have the `expected` sizes and BLAKE3 hashes,
/// in the order faces, owner, neighbour.
pub(crate) fn verify_topology(
    base_dir: &Path,
    target_dir: &Path,
    patch: &Path,
    expected: [(u64, blake3::Hash); 3],
) -> Result<()> {
    let paths = OUTPUT_FILES.map(|name| target_dir.join(name));
    for (path, (size, _)) in paths.iter().zip(expected) {
        if path.metadata()?.len() != size {
            return Err(bad("original topology size changed during encoding"));
        }
    }
    // A GPU-generated patch must also be usable by the original CPU decoder.
    let (identities, outputs) = reconstruct(base_dir, patch, None, Some(false), |label_start| {
        let split = label_start as u64;
        let labels = expected[0]
            .0
            .checked_sub(split)
            .ok_or_else(|| bad("original faces file is shorter than its patch declares"))?;
        Ok([
            Matching::open(&paths[0], 0, split)?,
            Matching::open(&paths[0], split, labels)?,
            Matching::open(&paths[1], 0, expected[1].0)?,
            Matching::open(&paths[2], 0, expected[2].0)?,
        ])
    })?;
    if [
        outputs.offsets,
        outputs.labels,
        outputs.owner.inner,
        outputs.neighbour.inner,
    ]
    .iter()
    .any(|stream| stream.0.limit() != 0)
    {
        return Err(bad("decoded topology is shorter than the original target"));
    }
    // Owner and neighbour were hashed while decoding. Faces was decoded as two interleaved
    // streams, so hash the original bytes that both of them matched.
    let mut timing = super::profile::Timer::start();
    identities[0].verify(&paths[0])?;
    timing.lap("decode.final_faces_hash_trial");
    for ((identity, (size, hash)), path) in identities.iter().zip(expected).zip(&paths) {
        identity.verify_measured(Identity::measured(size, hash), path)?;
    }
    Ok(())
}

/// Validate the patch and baseline, then decode into the streams made by `open`, which
/// receives the position of the label payload in `faces`. Returns the target identities;
/// owner and neighbour are already verified, while the caller must check `faces`.
fn reconstruct<W: Write>(
    base_dir: &Path,
    patch: &Path,
    report: Option<&dyn Fn(&str)>,
    gpu: Option<bool>,
    open: impl FnOnce(usize) -> Result<[W; 4]>,
) -> Result<([Identity; 3], payload::Outputs<W>)> {
    // Also refuse a trial decode where the real one could not publish its result.
    if !cfg!(any(target_os = "linux", target_os = "macos", windows)) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "atomic no-replace publication is not supported on this platform",
        ));
    }
    let start = Instant::now();
    let mut timing = super::profile::Timer::start();
    let bytes = mmap(patch)?;
    let mut input = Reader::verified(&bytes)?;
    timing.lap("decode.patch_hash");
    for name in BASE_FILES {
        Identity::read(&mut input)?.verify(&base_dir.join(name))?;
    }
    timing.lap("decode.base_hashes");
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
    timing.lap("decode.open_mesh");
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
    timing.lap("decode.vertex_inverse");
    let face_map = unpack.map(&mut input, layout.faces)?;
    validate_faces(&face_map, base.faces.len())?;
    timing.lap("decode.face_map");
    let cell_inverse = invert(&unpack.map(&mut input, layout.cells)?, base_cells, "cell")?;
    timing.lap("decode.cell_inverse");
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
    let label_start = framing[0].len() + (layout.faces + 1) * 4 + framing[1].len();
    let replay = super::cuda::Replay::open(&base, &vertex_inverse, &cell_inverse, gpu);
    timing.lap("decode.prepare_replay");
    let outputs = payload::decode(
        &mut input,
        &mut unpack,
        &predict,
        &layout,
        payload::Vertices {
            inverse: &vertex_inverse,
            replay: replay.as_ref(),
        },
        &framing,
        open(label_start)?,
    )?;
    timing.lap("decode.payload");
    for (identity, hash, name) in [
        (&target_id[1], &outputs.owner.hash, "owner"),
        (&target_id[2], &outputs.neighbour.hash, "neighbour"),
    ] {
        identity.verify_measured(
            Identity::measured(hash.count(), hash.finalize()),
            Path::new(name),
        )?;
    }
    progress!(
        report,
        "topology payload reconstruction: {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    Ok((target_id, outputs))
}
