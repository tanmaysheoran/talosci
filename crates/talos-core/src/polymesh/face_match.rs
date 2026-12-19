//! Exact face matching through disk buckets of canonical polygon cycles.
//!
//! Parallel stages on the Rayon pool (a one-thread pool or a small input runs the serial loops):
//! - partition: batches of `PARTITION_BATCH` faces are validated, mapped, classified and
//!   canonicalised in runs, then written in face order, so bucket files, face classes and the
//!   first reported error equal a serial pass;
//! - per bucket: record hashing, in-place parallel unstable sort, and classification of groups
//!   of identical cycles with one statistics accumulator per task;
//! - the next bucket is read while the current one is processed, within `MAX_PREFETCH_BYTES`.
//!
//! Publication into the face map stays serial. No result depends on the number of workers.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::ops::Range;
use std::path::Path;
use std::time::Instant;

use rayon::prelude::*;

use super::foam::{bad, word_at, Mesh, Result, NONE};
use super::precision::{self, Histogram, UNPAIRED};

const BUCKETS: usize = 128;
const _: () = assert!(BUCKETS <= 256, "partition runs store bucket ids as bytes");
// A 20-byte triangle is the smallest record, with a 24-byte index record. The next bucket is
// read during this one's sort and matching only when their raw bytes total at most this, so
// the two need at most about 352 MiB; a larger or skewed bucket is always held alone.
const MAX_PREFETCH_BYTES: u64 = 160 << 20;
const MIN_PREFETCH_BYTES: u64 = if cfg!(test) { 0 } else { 8 << 20 };
// A bucket with at least this many records hashes, sorts and classifies on the pool.
const PARALLEL_RECORDS: usize = if cfg!(test) { 4 } else { 1 << 15 };
// Faces per partition batch, encoded as four runs per worker. The reused run buffers take
// 10 + 4 * arity bytes per face of one batch, about 26 MiB for quadrilaterals. Meshes of at
// most 1/16 batch are encoded as one run. Tests use tiny bounds to reach the parallel paths.
const PARTITION_BATCH: usize = if cfg!(test) { 64 } else { 1 << 20 };
const TARGET_FLAG: u32 = 2;
const REVERSE_FLAG: u32 = 1;
// The hash of a classified record that publishes nothing.
const SKIP: u64 = u64::MAX;
const DEFLECTOR: &str = "Body_wheel_deflector";

#[derive(Default, Debug)]
struct Counts {
    total: usize,
    eligible: usize,
    missing_vertex: usize,
    no_match: usize,
    ambiguous: usize,
    retained: usize,
    forward: usize,
    reversed: usize,
    same_index: usize,
    separation: Histogram,
}

impl Counts {
    fn matched(&mut self, reversed: bool, same_index: bool, separation: Option<u8>) {
        self.retained += 1;
        self.reversed += usize::from(reversed);
        self.forward += usize::from(!reversed);
        self.same_index += usize::from(same_index);
        if let Some(separation) = separation {
            self.separation[separation as usize] += 1;
        }
    }

    fn merge(&mut self, other: &Self) {
        let Counts {
            total,
            eligible,
            missing_vertex,
            no_match,
            ambiguous,
            retained,
            forward,
            reversed,
            same_index,
            separation,
        } = other;
        self.total += total;
        self.eligible += eligible;
        self.missing_vertex += missing_vertex;
        self.no_match += no_match;
        self.ambiguous += ambiguous;
        self.retained += retained;
        self.forward += forward;
        self.reversed += reversed;
        self.same_index += same_index;
        for (sum, count) in self.separation.iter_mut().zip(separation) {
            *sum += count;
        }
    }

    fn report(&self, label: &str, with_precision: bool, report: &dyn Fn(&str)) {
        report(&format!(
            "{label}: total={} eligible={} missing_vertex={} eligible_no_match={} eligible_ambiguous={} retained={} forward={} reversed={} same_face_label={}",
            self.total, self.eligible, self.missing_vertex, self.no_match, self.ambiguous,
            self.retained, self.forward, self.reversed, self.same_index
        ));
        if with_precision {
            report(&precision::summary(label, &self.separation));
        }
    }
}

#[derive(Default)]
struct Stats {
    overall: Counts,
    internal: Counts,
    boundary: Counts,
    deflector: Counts,
    base_duplicate_keys: usize,
    base_duplicate_faces: usize,
    target_duplicate_keys: usize,
    target_duplicate_faces: usize,
    target_internal_to_boundary: usize,
    target_boundary_to_internal: usize,
    boundary_same_patch: usize,
    boundary_different_patch: usize,
}

impl Stats {
    fn counts(&mut self, target: &Mesh, face: usize, action: impl Fn(&mut Counts)) {
        action(&mut self.overall);
        if face < target.incidence.internal {
            action(&mut self.internal);
        } else {
            action(&mut self.boundary);
            if target.patch(face) == Some(DEFLECTOR) {
                action(&mut self.deflector);
            }
        }
    }

    /// Add a task's counts. Sums do not depend on how the work was split.
    fn merge(&mut self, other: &Self) {
        let Stats {
            overall,
            internal,
            boundary,
            deflector,
            base_duplicate_keys,
            base_duplicate_faces,
            target_duplicate_keys,
            target_duplicate_faces,
            target_internal_to_boundary,
            target_boundary_to_internal,
            boundary_same_patch,
            boundary_different_patch,
        } = other;
        self.overall.merge(overall);
        self.internal.merge(internal);
        self.boundary.merge(boundary);
        self.deflector.merge(deflector);
        self.base_duplicate_keys += base_duplicate_keys;
        self.base_duplicate_faces += base_duplicate_faces;
        self.target_duplicate_keys += target_duplicate_keys;
        self.target_duplicate_faces += target_duplicate_faces;
        self.target_internal_to_boundary += target_internal_to_boundary;
        self.target_boundary_to_internal += target_boundary_to_internal;
        self.boundary_same_patch += boundary_same_patch;
        self.boundary_different_patch += boundary_different_patch;
    }

    fn report(&self, with_precision: bool, report: &dyn Fn(&str)) {
        self.overall.report("target_faces", with_precision, report);
        self.internal
            .report("target_internal_faces", with_precision, report);
        self.boundary
            .report("target_boundary_faces", with_precision, report);
        self.deflector
            .report("target_deflector_faces", with_precision, report);
        report(&format!(
            "duplicate_canonical_cycles: base_keys={} base_faces={} eligible_target_keys={} eligible_target_faces={}",
            self.base_duplicate_keys, self.base_duplicate_faces, self.target_duplicate_keys,
            self.target_duplicate_faces
        ));
        report(&format!(
            "retained_patch_classification: same_patch={} different_patch={} target_internal_to_base_boundary={} target_boundary_to_base_internal={}",
            self.boundary_same_patch, self.boundary_different_patch,
            self.target_internal_to_boundary, self.target_boundary_to_internal
        ));
    }
}

/// Whether `len` records justify the pool. A one-thread pool always runs the serial loops.
fn parallel(len: usize) -> bool {
    len >= PARALLEL_RECORDS && rayon::current_num_threads() > 1
}

fn fingerprint(bytes: &[u8]) -> u64 {
    // The fingerprint groups and sorts records, but a match always compares the full cycle.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for word in bytes.chunks_exact(4) {
        let label = u32::from_le_bytes(word.try_into().unwrap());
        hash = (hash ^ u64::from(label)).wrapping_mul(0x100_0000_01b3);
    }
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^ (hash >> 33)
}

fn polygon(
    raw: &[u8],
    n_points: usize,
    map: Option<(&[u8], Option<&[u8]>)>,
    ring: &mut Vec<u32>,
    scratch: &mut Vec<u32>,
) -> Result<Option<u8>> {
    ring.clear();
    for bytes in raw.chunks_exact(4) {
        let label = u32::from_le_bytes(bytes.try_into().unwrap());
        if label as usize >= n_points {
            return Err(bad(format!(
                "invalid vertex label {label} (points={n_points})"
            )));
        }
        ring.push(label);
    }
    let duplicate = if ring.len() <= 16 {
        ring.iter()
            .enumerate()
            .any(|(i, vertex)| ring[..i].contains(vertex))
    } else {
        scratch.clear();
        scratch.extend_from_slice(ring);
        scratch.sort_unstable();
        scratch.windows(2).any(|pair| pair[0] == pair[1])
    };
    if duplicate {
        return Err(bad("repeated vertex label in polygon"));
    }
    let mut worst = 0;
    if let Some((map, classes)) = map {
        for label in ring {
            let target = *label as usize;
            *label = word_at(map, target);
            if *label == NONE {
                return Ok(None);
            }
            if let Some(classes) = classes {
                worst = worst.max(classes[target]);
            }
        }
    }
    Ok(Some(worst))
}

fn canonical_cycle(ring: &[u32], record: &mut Vec<u8>) -> bool {
    // Unique vertices (and an injective vertex map) make the minimum and winding unambiguous.
    let first = ring
        .iter()
        .enumerate()
        .min_by_key(|(_, label)| *label)
        .unwrap()
        .0;
    let (before, from_first) = ring.split_at(first);
    let previous = before.last().unwrap_or_else(|| ring.last().unwrap());
    let next = from_first.get(1).unwrap_or(&ring[0]);
    let reversed = previous < next;
    let mut append = |label: &u32| record.extend_from_slice(&label.to_le_bytes());
    if reversed {
        append(&ring[first]);
        before
            .iter()
            .rev()
            .chain(from_first[1..].iter().rev())
            .for_each(append);
    } else {
        from_first.iter().chain(before).for_each(append);
    }
    reversed
}

/// One run of consecutive faces in a partition batch. Its buffers are reused by every batch.
#[derive(Default)]
struct Run {
    start: usize,
    records: Vec<u8>,
    buckets: Vec<u8>,
    classes: Vec<u8>,
    stats: Stats,
    error: Option<io::Error>,
    ring: Vec<u32>,
    scratch: Vec<u32>,
}

impl Run {
    /// Encode `faces` as a serial pass would, stopping at the first invalid face.
    fn encode(
        &mut self,
        mesh: &Mesh,
        map: Option<(&[u8], Option<&[u8]>)>,
        faces: Range<usize>,
        with_classes: bool,
        with_stats: bool,
        skip_quads: bool,
    ) -> Result<()> {
        self.start = faces.start;
        self.records.clear();
        self.buckets.clear();
        self.classes.clear();
        for face in faces {
            let raw = mesh.faces.at(face)?;
            // Complete cycles of different arity can never be equal. The GPU
            // validated all four-label records, including unpaired ones.
            if skip_quads && raw.len() == 16 {
                continue;
            }
            let class = polygon(raw, mesh.n_points, map, &mut self.ring, &mut self.scratch)
                .map_err(|error| bad(format!("face {face}: {error}")))?;
            if with_classes {
                self.classes.push(class.unwrap_or(UNPAIRED));
            }
            if with_stats {
                self.stats.counts(mesh, face, |counts| {
                    counts.total += 1;
                    counts.eligible += usize::from(class.is_some());
                    counts.missing_vertex += usize::from(class.is_none());
                });
            }
            if class.is_none() {
                continue;
            }
            if self.ring.len() > (u32::MAX >> 2) as usize {
                return Err(bad(format!(
                    "face {face}: polygon exceeds scratch record arity"
                )));
            }
            let start = self.records.len();
            self.records.extend_from_slice(&(face as u32).to_le_bytes());
            self.records.extend_from_slice(&[0; 4]);
            let reversed = canonical_cycle(&self.ring, &mut self.records);
            let metadata = ((self.ring.len() as u32) << 2)
                | if map.is_some() { TARGET_FLAG } else { 0 }
                | u32::from(reversed);
            self.records[start + 4..start + 8].copy_from_slice(&metadata.to_le_bytes());
            let bucket = fingerprint(&self.records[start + 8..]) as usize & (BUCKETS - 1);
            self.buckets.push(bucket as u8);
        }
        Ok(())
    }
}

/// Write every eligible face's canonical record to its bucket. Runs of a batch are encoded in
/// parallel, then written in face order.
fn partition(
    mesh: &Mesh,
    map: Option<(&[u8], Option<&[u8]>)>,
    mut face_classes: Option<&mut [u8]>,
    writers: &mut [BufWriter<File>],
    stats: Option<&mut Stats>,
    skip_quads: bool,
) -> Result<()> {
    let n = mesh.faces.len();
    let workers = rayon::current_num_threads();
    let tasks = if workers > 1 && n > PARTITION_BATCH / 16 {
        4 * workers
    } else {
        1
    };
    let run = PARTITION_BATCH.div_ceil(tasks);
    let mut runs: Vec<Run> = (0..tasks).map(|_| Run::default()).collect();
    let (with_classes, with_stats) = (face_classes.is_some(), stats.is_some());
    if !skip_quads {
        mesh.faces.prefetch(0, run * tasks);
    }
    for batch in (0..n).step_by(run * tasks) {
        let mut timing = super::profile::Timer::start();
        if !skip_quads {
            mesh.faces.prefetch(batch + run * tasks, run * tasks);
        }
        let encode = |(index, out): (usize, &mut Run)| {
            let start = (batch + index * run).min(n);
            let faces = start..(start + run).min(n);
            let result = out.encode(mesh, map, faces, with_classes, with_stats, skip_quads);
            out.error = result.err();
        };
        if tasks == 1 {
            encode((0, &mut runs[0]));
        } else {
            runs.par_iter_mut().enumerate().for_each(encode);
        }
        timing.lap("partition.canonicalize");
        for out in &mut runs {
            // Runs are in face order, so this is the error a serial pass reports.
            if let Some(error) = out.error.take() {
                return Err(error);
            }
            if let Some(face_classes) = face_classes.as_deref_mut() {
                face_classes[out.start..out.start + out.classes.len()]
                    .copy_from_slice(&out.classes);
            }
            let mut pos = 0;
            for &bucket in &out.buckets {
                let end = pos + 8 + 4 * (word_at(&out.records[pos..], 1) >> 2) as usize;
                writers[usize::from(bucket)].write_all(&out.records[pos..end])?;
                pos = end;
            }
        }
        timing.lap("partition.scatter_write");
    }
    if let Some(stats) = stats {
        for out in &runs {
            stats.merge(&out.stats);
        }
    }
    Ok(())
}

/// A partition record's cycle. `hash` orders and groups records; classification then replaces
/// it with the record's publication: SKIP, or the target face and its unique baseline face.
struct Record {
    hash: u64,
    start: usize,
    end: usize,
}

impl Record {
    fn cycle<'a>(&self, bytes: &'a [u8]) -> &'a [u8] {
        &bytes[self.start..self.end]
    }

    fn metadata(&self, bytes: &[u8]) -> u32 {
        word_at(&bytes[self.start - 4..], 0)
    }

    fn face(&self, bytes: &[u8]) -> usize {
        word_at(&bytes[self.start - 8..], 0) as usize
    }
}

/// Parse a bucket and sort it by `key`, then by cycle, in place. `key` only orders records:
/// groups always compare full cycles, which tests check with a constant key.
fn sorted_records(bytes: &[u8], key: impl Fn(&[u8]) -> u64 + Sync) -> Result<Vec<Record>> {
    let mut timing = super::profile::Timer::start();
    let mut records = Vec::with_capacity(bytes.len() / 20);
    let mut pos = 0;
    while pos < bytes.len() {
        if bytes.len() - pos < 8 {
            return Err(bad("truncated partition record header"));
        }
        let arity = (word_at(&bytes[pos..], 1) >> 2) as usize;
        let start = pos + 8;
        let end = start + arity * 4;
        if arity < 3 || end > bytes.len() {
            return Err(bad("invalid partition polygon record"));
        }
        records.push(Record {
            hash: 0,
            start,
            end,
        });
        pos = end;
    }
    timing.lap("bucket.parse");
    let hash = |record: &mut Record| record.hash = key(record.cycle(bytes));
    let order = |a: &Record, b: &Record| {
        a.hash
            .cmp(&b.hash)
            .then_with(|| a.cycle(bytes).cmp(b.cycle(bytes)))
    };
    if parallel(records.len()) {
        records.par_iter_mut().for_each(hash);
        timing.lap("bucket.hash");
        records.par_sort_unstable_by(order);
    } else {
        records.iter_mut().for_each(hash);
        timing.lap("bucket.hash");
        records.sort_unstable_by(order);
    }
    timing.lap("bucket.sort");
    Ok(records)
}

/// Read-only inputs of the per-face statistics.
#[derive(Clone, Copy)]
struct Census<'a> {
    base: &'a Mesh,
    target: &'a Mesh,
    face_classes: &'a [u8],
}

/// Count one group of identical cycles (only with a census) and leave each record's
/// publication in its `hash`.
fn classify(group: &mut [Record], bytes: &[u8], census: Option<Census<'_>>, stats: &mut Stats) {
    let (mut n_base, mut n_target, mut base_index, mut target_index) = (0, 0, 0, 0);
    for (index, record) in group.iter().enumerate() {
        if record.metadata(bytes) & TARGET_FLAG == 0 {
            n_base += 1;
            base_index = index;
        } else {
            n_target += 1;
            target_index = index;
        }
    }
    let pair = (n_base == 1 && n_target == 1).then(|| {
        let (old, new) = (&group[base_index], &group[target_index]);
        let reversed = (old.metadata(bytes) ^ new.metadata(bytes)) & REVERSE_FLAG != 0;
        (old.face(bytes), new.face(bytes), reversed)
    });
    if let Some(census) = census {
        if n_base > 1 {
            stats.base_duplicate_keys += 1;
            stats.base_duplicate_faces += n_base;
        }
        if n_target > 1 {
            stats.target_duplicate_keys += 1;
            stats.target_duplicate_faces += n_target;
        }
        if let Some((old, new, reversed)) = pair {
            stats.counts(census.target, new, |counts| {
                counts.matched(reversed, new == old, census.face_classes.get(new).copied());
            });
            match (census.base.patch(old), census.target.patch(new)) {
                (Some(a), Some(b)) if a == b => stats.boundary_same_patch += 1,
                (Some(_), Some(_)) => stats.boundary_different_patch += 1,
                (Some(_), None) => stats.target_internal_to_boundary += 1,
                (None, Some(_)) => stats.target_boundary_to_internal += 1,
                (None, None) => {}
            }
        } else {
            for record in group
                .iter()
                .filter(|r| r.metadata(bytes) & TARGET_FLAG != 0)
            {
                stats.counts(census.target, record.face(bytes), |counts| {
                    counts.no_match += usize::from(n_base == 0);
                    counts.ambiguous += usize::from(n_base > 0);
                });
            }
        }
    }
    for record in group.iter_mut() {
        record.hash = SKIP;
    }
    if let Some((old, new, _)) = pair {
        // Face labels are below 2^31, so a publication never equals SKIP.
        group[target_index].hash = ((new as u64) << 32) | old as u64;
    }
}

/// Classify a sorted bucket's groups, on the pool for a large bucket, then publish its
/// one-to-one matches serially.
fn match_bucket(
    bytes: &[u8],
    records: &mut [Record],
    map: &mut [u32],
    stats: Option<(&mut Stats, Census<'_>)>,
) {
    let mut timing = super::profile::Timer::start();
    let same = |a: &Record, b: &Record| a.hash == b.hash && a.cycle(bytes) == b.cycle(bytes);
    let census = stats.as_ref().map(|(_, census)| *census);
    let step = |mut local: Stats, group: &mut [Record]| {
        classify(group, bytes, census, &mut local);
        local
    };
    let local = if parallel(records.len()) {
        records
            .par_chunk_by_mut(same)
            .fold(Stats::default, step)
            .reduce(Stats::default, |mut a, b| {
                a.merge(&b);
                a
            })
    } else {
        records.chunk_by_mut(same).fold(Stats::default(), step)
    };
    if let Some((stats, _)) = stats {
        stats.merge(&local);
    }
    timing.lap("bucket.exact_groups");
    // Every target face has at most one record, so these writes are disjoint.
    for record in records.iter() {
        if record.hash != SKIP {
            map[(record.hash >> 32) as usize] = record.hash as u32;
        }
    }
    timing.lap("bucket.publish");
}

pub fn match_faces(
    base: &Mesh,
    target: &Mesh,
    vertex_map: &[u8],
    vertex_classes: Vec<u8>,
    tmp: &Path,
    report: &dyn Fn(&str),
) -> Result<(Vec<u32>, Vec<u8>)> {
    match_impl(
        base,
        target,
        vertex_map,
        Some(vertex_classes),
        tmp,
        Some(report),
        None,
    )
}

pub(super) fn match_face_ids(
    base: &Mesh,
    target: &Mesh,
    vertex_map: &[u8],
    tmp: &Path,
    report: Option<&dyn Fn(&str)>,
    preference: Option<bool>,
) -> Result<(Vec<u32>, Option<Vec<u8>>)> {
    // Detailed reports also need ambiguity, class and winding statistics for
    // every face. Keep that diagnostic path on the reference matcher.
    let mut timing = super::profile::Timer::start();
    let quads = if report.is_none() {
        super::cuda::match_quads(base, target, vertex_map, preference)
    } else {
        None
    };
    timing.lap("faces.gpu_quads");
    let (initial, codes) = quads.unzip();
    let (ids, _) = match_impl(base, target, vertex_map, None, tmp, report, initial)?;
    Ok((ids, codes))
}

fn match_impl(
    base: &Mesh,
    target: &Mesh,
    vertex_map: &[u8],
    vertex_classes: Option<Vec<u8>>,
    tmp: &Path,
    report: Option<&dyn Fn(&str)>,
    initial: Option<Vec<u32>>,
) -> Result<(Vec<u32>, Vec<u8>)> {
    let skip_quads = initial.is_some();
    debug_assert!(!skip_quads || (vertex_classes.is_none() && report.is_none()));
    let scratch = tempfile::Builder::new()
        .prefix("polymesh-connectivity-")
        .tempdir_in(tmp)?;
    let paths: Vec<_> = (0..BUCKETS)
        .map(|i| scratch.path().join(i.to_string()))
        .collect();
    let mut writers = paths
        .iter()
        .map(|path| File::create(path).map(|file| BufWriter::with_capacity(256 * 1024, file)))
        .collect::<Result<Vec<_>>>()?;
    let mut timing = super::profile::Timer::start();
    let mut stats = report.map(|_| Stats::default());
    let start = Instant::now();
    partition(base, None, None, &mut writers, None, skip_quads)
        .map_err(|error| bad(format!("base: {error}")))?;
    timing.lap("faces.base_partition");
    progress!(
        report,
        "base face partition: {:.2}s",
        start.elapsed().as_secs_f64()
    );
    let start = Instant::now();
    let with_precision = vertex_classes.is_some();
    let mut face_classes = if with_precision {
        vec![UNPAIRED; target.faces.len()]
    } else {
        Vec::new()
    };
    partition(
        target,
        Some((vertex_map, vertex_classes.as_deref())),
        with_precision.then_some(face_classes.as_mut_slice()),
        &mut writers,
        stats.as_mut(),
        skip_quads,
    )
    .map_err(|error| bad(format!("target: {error}")))?;
    drop(vertex_classes);
    for writer in &mut writers {
        writer.flush()?;
    }
    drop(writers);
    timing.lap("faces.target_partition");
    progress!(
        report,
        "target face partition: {:.2}s",
        start.elapsed().as_secs_f64()
    );

    let start = Instant::now();
    let mut face_map = initial.unwrap_or_else(|| vec![NONE; target.faces.len()]);
    let census = Census {
        base,
        target,
        face_classes: &face_classes,
    };
    let mut prefetched = None;
    for (index, path) in paths.iter().enumerate() {
        let bytes = match prefetched.take() {
            Some(bytes) => bytes,
            None => fs::read(path)?,
        };
        let next = match paths.get(index + 1) {
            Some(next) => {
                let raw = (bytes.len() as u64).saturating_add(fs::metadata(next)?.len());
                (MIN_PREFETCH_BYTES..=MAX_PREFETCH_BYTES)
                    .contains(&raw)
                    .then_some(next)
            }
            None => None,
        };
        let bucket_stats = stats.as_mut().map(|stats| (stats, census));
        let process = || -> Result<()> {
            let mut records = sorted_records(&bytes, fingerprint)?;
            match_bucket(&bytes, &mut records, &mut face_map, bucket_stats);
            Ok(())
        };
        let (matched, read) = match next {
            Some(next) => rayon::join(process, || fs::read(next).map(Some)),
            None => (process(), Ok(None)),
        };
        matched?;
        prefetched = read?;
        fs::remove_file(path)?;
    }
    timing.lap("faces.match_buckets");
    if let Some((report, stats)) = report.zip(stats) {
        stats.report(with_precision, report);
    }
    progress!(
        report,
        "face matching: {:.2}s",
        start.elapsed().as_secs_f64()
    );
    scratch.close()?;
    Ok((face_map, face_classes))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;

    use super::*;

    pub(crate) fn pool(threads: usize) -> rayon::ThreadPool {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
    }

    fn write_foam(dir: &Path, object: &str, class: &str, body: &[u8]) {
        let mut file =
            format!("FoamFile {{ format binary; class {class}; object {object}; }}\n").into_bytes();
        file.extend_from_slice(body);
        fs::write(dir.join(object), file).unwrap();
    }

    fn list(words: &[u32]) -> Vec<u8> {
        let mut bytes = format!("{}(", words.len()).into_bytes();
        bytes.extend(words.iter().flat_map(|word| word.to_le_bytes()));
        bytes.push(b')');
        bytes
    }

    /// Write and open a mesh whose boundary is split between a wall and the deflector.
    pub(crate) fn mesh(
        dir: &Path,
        polygons: &[Vec<u32>],
        n_points: usize,
        owners: &[u32],
        neighbours: &[u32],
    ) -> Mesh {
        fs::create_dir(dir).unwrap();
        let mut points = format!("{n_points}(").into_bytes();
        points.resize(points.len() + 24 * n_points, 0);
        points.push(b')');
        write_foam(dir, "points", "vectorField", &points);
        let mut offsets = vec![0];
        let mut labels = Vec::new();
        for ring in polygons {
            labels.extend_from_slice(ring);
            offsets.push(labels.len() as u32);
        }
        let mut faces = list(&offsets);
        faces.extend(list(&labels));
        write_foam(dir, "faces", "faceCompactList", &faces);
        let (internal, n) = (neighbours.len(), polygons.len());
        let middle = (internal + n) / 2;
        let boundary = format!(
            "2(wall {{ startFace {internal}; nFaces {}; }} \
             {DEFLECTOR} {{ startFace {middle}; nFaces {}; }})",
            middle - internal,
            n - middle
        );
        write_foam(dir, "boundary", "polyBoundaryMesh", boundary.as_bytes());
        write_foam(dir, "owner", "labelList", &list(owners));
        write_foam(dir, "neighbour", "labelList", &list(neighbours));
        Mesh::open(dir).unwrap()
    }

    fn canonical(ring: &[u32]) -> (Vec<u8>, bool) {
        let mut bytes = Vec::new();
        let reversed = canonical_cycle(ring, &mut bytes);
        (bytes, reversed)
    }

    #[test]
    fn cycles_allow_rotation_and_reversal_but_not_arbitrary_permutation() {
        let (cycle, winding) = canonical(&[9, 2, 7, 5]);
        assert_eq!((cycle.clone(), winding), canonical(&[7, 5, 9, 2]));
        assert_eq!((cycle.clone(), !winding), canonical(&[5, 7, 2, 9]));
        assert_ne!(cycle, canonical(&[9, 2, 5, 7]).0);
    }

    #[test]
    fn polygon_checks_raw_labels_even_if_not_paired() {
        let bytes = |values: &[u32]| {
            values
                .iter()
                .flat_map(|&v| v.to_le_bytes())
                .collect::<Vec<_>>()
        };
        let map = bytes(&[3, NONE, 5]);
        let classes = [0, UNPAIRED, 4];
        let map = Some((map.as_slice(), Some(classes.as_slice())));
        let mut ring = Vec::new();
        let mut scratch = Vec::new();
        assert_eq!(
            polygon(&bytes(&[0, 1, 2]), 3, map, &mut ring, &mut scratch).unwrap(),
            None
        );
        assert!(polygon(&bytes(&[1, 2, 3]), 3, map, &mut ring, &mut scratch).is_err());
        assert!(polygon(&bytes(&[0, 1, 0]), 3, map, &mut ring, &mut scratch).is_err());
    }

    #[test]
    fn colliding_hashes_group_only_identical_cycles_with_any_worker_count() {
        const K: u32 = 64;
        let mut bytes = Vec::new();
        let mut put = |face: u32, flags: u32, cycle: &[u32]| {
            bytes.extend_from_slice(&face.to_le_bytes());
            bytes.extend_from_slice(&(((cycle.len() as u32) << 2) | flags).to_le_bytes());
            bytes.extend(cycle.iter().flat_map(|label| label.to_le_bytes()));
        };
        for k in 0..K {
            put(10 + k, TARGET_FLAG, &[100 + k, 200 + k, 300 + k]);
            put(10 + K - 1 - k, 0, &[100 + k, 200 + k, 300 + k]);
        }
        // A cycle and its extension match separately; a duplicate on either side, or a
        // missing baseline cycle, publishes nothing.
        put(0, 0, &[1, 2, 3]);
        put(7, TARGET_FLAG | REVERSE_FLAG, &[1, 2, 3]);
        put(1, 0, &[1, 2, 3, 4]);
        put(3, TARGET_FLAG, &[1, 2, 3, 4]);
        put(2, 0, &[1, 3, 2]);
        put(4, TARGET_FLAG, &[1, 3, 2]);
        put(5, TARGET_FLAG, &[1, 3, 2]);
        put(3, 0, &[5, 6, 7]);
        put(4, 0, &[5, 6, 7]);
        put(6, TARGET_FLAG, &[5, 6, 7]);
        put(0, TARGET_FLAG, &[9, 10, 11]);
        let mut expected = vec![NONE; 10 + K as usize];
        expected[7] = 0;
        expected[3] = 1;
        for k in 0..K {
            expected[(10 + k) as usize] = 10 + K - 1 - k;
        }
        let keys: [fn(&[u8]) -> u64; 2] = [fingerprint, |_| 0];
        for key in keys {
            for threads in [1, 4] {
                let map = pool(threads).install(|| {
                    let mut records = sorted_records(&bytes, key).unwrap();
                    let mut map = vec![NONE; expected.len()];
                    match_bucket(&bytes, &mut records, &mut map, None);
                    map
                });
                assert_eq!(map, expected, "threads={threads}");
            }
        }
    }

    #[test]
    fn parallel_partition_and_matching_equal_one_worker() {
        const N: usize = 601;
        let points = N + 4;
        // Target vertex t is baseline vertex points - 1 - t, except for the unpaired vertex 50.
        let flip = |label: u32| (points - 1) as u32 - label;
        let pair = |label: u32| if label == 50 { NONE } else { flip(label) };
        let mut base_faces: Vec<Vec<u32>> = (0..N as u32)
            .map(|face| (face..face + 3 + (face & 1)).collect())
            .collect();
        base_faces[N - 1] = base_faces[N - 3].clone();
        let mut target_faces: Vec<Vec<u32>> = (0..N)
            .map(|face| {
                let mut ring: Vec<u32> = base_faces[face * 5 % N]
                    .iter()
                    .map(|&label| flip(label))
                    .collect();
                let rotation = face % ring.len();
                ring.rotate_left(rotation);
                if face % 2 == 0 {
                    ring.reverse();
                }
                ring
            })
            .collect();
        target_faces[1] = target_faces[0].clone();
        let cells = |internal: u32| -> (Vec<u32>, Vec<u32>) {
            (
                (0..N as u32).map(|face| face / 2).collect(),
                (0..internal).map(|face| face / 2 + 1).collect(),
            )
        };
        let tmp = tempfile::tempdir().unwrap();
        let (owners, neighbours) = cells(200);
        let base = mesh(
            &tmp.path().join("base"),
            &base_faces,
            points,
            &owners,
            &neighbours,
        );
        let (owners, neighbours) = cells(300);
        let open = |name: &str, faces: &[Vec<u32>]| {
            mesh(&tmp.path().join(name), faces, points, &owners, &neighbours)
        };
        let vertex_map: Vec<u8> = (0..points as u32)
            .flat_map(|label| pair(label).to_le_bytes())
            .collect();
        let classes: Vec<u8> = (0..points)
            .map(|label| {
                if label == 50 {
                    UNPAIRED
                } else {
                    (label % 6) as u8
                }
            })
            .collect();
        let run = |threads: usize, target: &Mesh| {
            let lines = Mutex::new(Vec::new());
            let result = pool(threads).install(|| {
                // Only the timings may differ between worker counts.
                let report = |line: &str| {
                    if !line.ends_with('s') {
                        lines.lock().unwrap().push(line.to_owned());
                    }
                };
                match_faces(
                    &base,
                    target,
                    &vertex_map,
                    classes.clone(),
                    tmp.path(),
                    &report,
                )
            });
            (result, lines.into_inner().unwrap())
        };

        let target = open("target", &target_faces);
        let (result, lines) = run(1, &target);
        let (face_map, face_classes) = result.unwrap();
        assert_eq!(
            (face_map[0], face_map[1], face_map[2], face_classes[2]),
            (NONE, NONE, 10, 5)
        );
        let duplicates = "base_keys=1 base_faces=2 eligible_target_keys=2 eligible_target_faces=4";
        assert!(
            lines.iter().any(|line| line.contains(duplicates)),
            "{lines:?}"
        );
        for threads in [2, 4] {
            let (result, parallel_lines) = run(threads, &target);
            assert_eq!(result.unwrap(), (face_map.clone(), face_classes.clone()));
            assert_eq!(parallel_lines, lines);
        }

        // Two invalid faces in different runs of one batch: the first is reported.
        let mut broken = target_faces;
        broken[300][0] = points as u32 + 1;
        broken[310][1] = points as u32 + 7;
        let broken = open("broken", &broken);
        for threads in [1, 4] {
            let error = run(threads, &broken).0.unwrap_err().to_string();
            assert!(
                error.starts_with("target: face 300: invalid vertex label"),
                "{error}"
            );
        }
    }
}
