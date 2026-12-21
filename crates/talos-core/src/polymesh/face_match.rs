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
const MAX_PREFETCH_BYTES: u64 = 160 << 20;
const MIN_PREFETCH_BYTES: u64 = if cfg!(test) { 0 } else { 8 << 20 };
const PARALLEL_RECORDS: usize = if cfg!(test) { 4 } else { 1 << 15 };
const PARTITION_BATCH: usize = if cfg!(test) { 64 } else { 1 << 20 };
const TARGET_FLAG: u32 = 2;
const REVERSE_FLAG: u32 = 1;
const SKIP: u64 = u64::MAX;
const DEFLECTOR: &str = "Body_wheel_deflector";

mod statistics;
use statistics::Stats;
/// Whether `len` records justify the pool. A one-thread pool always runs the serial loops.
fn parallel(len: usize) -> bool {
    len >= PARALLEL_RECORDS && rayon::current_num_threads() > 1
}

mod cycles;
use cycles::*;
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
pub(crate) mod tests;
