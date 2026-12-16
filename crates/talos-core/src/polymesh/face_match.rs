use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::Instant;

use super::foam::{bad, word_at, Mesh, Result, NONE};
use super::precision::{self, Histogram, UNPAIRED};

const BUCKETS: usize = 128;
// A 20-byte triangle is the smallest record. One 24-byte index record per triangle
// means two buckets within this raw-byte budget need at most about 352 MiB together.
const PARALLEL_BUCKET_BYTES: u64 = 160 << 20;
const MIN_PARALLEL_BUCKET_BYTES: u64 = 8 << 20;
const TARGET_FLAG: u32 = 2;
const REVERSE_FLAG: u32 = 1;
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

struct TargetPartition<'a> {
    vertex_map: &'a [u8],
    vertex_classes: Option<&'a [u8]>,
    face_classes: Option<&'a mut [u8]>,
}

fn partition(
    mesh: &Mesh,
    mut target: Option<TargetPartition<'_>>,
    writers: &mut [BufWriter<File>],
    mut stats: Option<&mut Stats>,
) -> Result<()> {
    let mut ring = Vec::new();
    let mut scratch = Vec::new();
    let mut record = Vec::new();
    for face in 0..mesh.faces.len() {
        let raw = mesh.faces.at(face)?;
        let map = target.as_ref().map(|t| (t.vertex_map, t.vertex_classes));
        let class = polygon(raw, mesh.n_points, map, &mut ring, &mut scratch)
            .map_err(|error| bad(format!("face {face}: {error}")))?;
        if let Some(target) = &mut target {
            if let Some(classes) = &mut target.face_classes {
                classes[face] = class.unwrap_or(UNPAIRED);
            }
            if let Some(stats) = stats.as_deref_mut() {
                stats.counts(mesh, face, |counts| {
                    counts.total += 1;
                    counts.eligible += usize::from(class.is_some());
                    counts.missing_vertex += usize::from(class.is_none());
                });
            }
        }
        if class.is_none() {
            continue;
        }
        if ring.len() > (u32::MAX >> 2) as usize {
            return Err(bad(format!(
                "face {face}: polygon exceeds scratch record arity"
            )));
        }
        record.clear();
        record.extend_from_slice(&(face as u32).to_le_bytes());
        record.extend_from_slice(&[0; 4]);
        let reversed = canonical_cycle(&ring, &mut record);
        let metadata = ((ring.len() as u32) << 2)
            | if map.is_some() { TARGET_FLAG } else { 0 }
            | u32::from(reversed);
        record[4..8].copy_from_slice(&metadata.to_le_bytes());
        let bucket = fingerprint(&record[8..]) as usize & (BUCKETS - 1);
        writers[bucket].write_all(&record)?;
    }
    Ok(())
}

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

fn sorted_records(bytes: &[u8]) -> Result<Vec<Record>> {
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
            hash: fingerprint(&bytes[start..end]),
            start,
            end,
        });
        pos = end;
    }
    records.sort_unstable_by(|a, b| {
        a.hash
            .cmp(&b.hash)
            .then_with(|| a.cycle(bytes).cmp(b.cycle(bytes)))
    });
    Ok(records)
}

fn match_bucket(
    (bytes, records): (Vec<u8>, Vec<Record>),
    base: &Mesh,
    target: &Mesh,
    map: &mut [u32],
    face_classes: &[u8],
    mut stats: Option<&mut Stats>,
) {
    let bytes = bytes.as_slice();
    for group in records.chunk_by(|a, b| a.hash == b.hash && a.cycle(bytes) == b.cycle(bytes)) {
        let mut base_record = None;
        let mut target_record = None;
        let mut n_base = 0;
        let mut n_target = 0;
        for record in group {
            if record.metadata(bytes) & TARGET_FLAG == 0 {
                n_base += 1;
                base_record = Some(record);
            } else {
                n_target += 1;
                target_record = Some(record);
            }
        }
        if let Some(stats) = stats.as_deref_mut() {
            if n_base > 1 {
                stats.base_duplicate_keys += 1;
                stats.base_duplicate_faces += n_base;
            }
            if n_target > 1 {
                stats.target_duplicate_keys += 1;
                stats.target_duplicate_faces += n_target;
            }
        }
        if n_base == 1 && n_target == 1 {
            let base_record = base_record.unwrap();
            let target_record = target_record.unwrap();
            let old = base_record.face(bytes);
            let new = target_record.face(bytes);
            let reversed =
                (base_record.metadata(bytes) ^ target_record.metadata(bytes)) & REVERSE_FLAG != 0;
            map[new] = old as u32;
            if let Some(stats) = stats.as_deref_mut() {
                stats.counts(target, new, |counts| {
                    counts.matched(reversed, new == old, face_classes.get(new).copied());
                });
                match (base.patch(old), target.patch(new)) {
                    (Some(a), Some(b)) if a == b => stats.boundary_same_patch += 1,
                    (Some(_), Some(_)) => stats.boundary_different_patch += 1,
                    (Some(_), None) => stats.target_internal_to_boundary += 1,
                    (None, Some(_)) => stats.target_boundary_to_internal += 1,
                    (None, None) => {}
                }
            }
        } else if let Some(stats) = stats.as_deref_mut() {
            for record in group
                .iter()
                .filter(|r| r.metadata(bytes) & TARGET_FLAG != 0)
            {
                stats.counts(target, record.face(bytes), |counts| {
                    counts.no_match += usize::from(n_base == 0);
                    counts.ambiguous += usize::from(n_base > 0);
                });
            }
        }
    }
}

fn prepare_bucket(path: &Path) -> Result<(Vec<u8>, Vec<Record>)> {
    let bytes = fs::read(path)?;
    let records = sorted_records(&bytes)?;
    Ok((bytes, records))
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
    )
}

pub(super) fn match_face_ids(
    base: &Mesh,
    target: &Mesh,
    vertex_map: &[u8],
    tmp: &Path,
    report: Option<&dyn Fn(&str)>,
) -> Result<Vec<u32>> {
    Ok(match_impl(base, target, vertex_map, None, tmp, report)?.0)
}

fn match_impl(
    base: &Mesh,
    target: &Mesh,
    vertex_map: &[u8],
    vertex_classes: Option<Vec<u8>>,
    tmp: &Path,
    report: Option<&dyn Fn(&str)>,
) -> Result<(Vec<u32>, Vec<u8>)> {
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
    let mut stats = report.map(|_| Stats::default());
    let start = Instant::now();
    partition(base, None, &mut writers, None).map_err(|error| bad(format!("base: {error}")))?;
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
    let partition_input = TargetPartition {
        vertex_map,
        vertex_classes: vertex_classes.as_deref(),
        face_classes: with_precision.then_some(face_classes.as_mut_slice()),
    };
    partition(target, Some(partition_input), &mut writers, stats.as_mut())
        .map_err(|error| bad(format!("target: {error}")))?;
    drop(vertex_classes);
    for writer in &mut writers {
        writer.flush()?;
    }
    drop(writers);
    progress!(
        report,
        "target face partition: {:.2}s",
        start.elapsed().as_secs_f64()
    );

    let start = Instant::now();
    let mut face_map = vec![NONE; target.faces.len()];
    for pair in paths.chunks(2) {
        let mut apply = |path: &Path, prepared| -> Result<()> {
            match_bucket(
                prepared,
                base,
                target,
                &mut face_map,
                &face_classes,
                stats.as_mut(),
            );
            fs::remove_file(path)
        };
        if let [first, second] = pair {
            let raw_bytes = fs::metadata(first)?
                .len()
                .saturating_add(fs::metadata(second)?.len());
            if (MIN_PARALLEL_BUCKET_BYTES..=PARALLEL_BUCKET_BYTES).contains(&raw_bytes) {
                // Sorting and parsing are independent; publication to the injective face map
                // stays sequential. An oversized/skewed bucket is never processed concurrently.
                let (first_data, second_data) =
                    rayon::join(|| prepare_bucket(first), || prepare_bucket(second));
                apply(first, first_data?)?;
                apply(second, second_data?)?;
                continue;
            }
        }
        for path in pair {
            apply(path, prepare_bucket(path)?)?;
        }
    }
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
mod tests {
    use super::*;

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
}
