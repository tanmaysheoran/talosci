use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

use super::container::{Identity, Layout, Pack, Reader, Unpack, Writer, FACE_BLOCK, WORD_LIMIT};
use super::foam::{bad, word_at, Mesh, Result, NONE};

pub struct Predictors<'a> {
    pub base: &'a Mesh,
    pub face_map: &'a [u32],
    pub cell_inverse: &'a [u32],
}

impl Predictors<'_> {
    fn incidence(&self, face: usize, previous_owner: u32, previous_neighbour: u32) -> [u32; 2] {
        let old_face = self.face_map[face];
        if old_face == NONE {
            return [previous_owner, previous_neighbour];
        }
        let [a, b] = self.base.incidence.at(old_face as usize).map(|cell| {
            self.cell_inverse
                .get(cell as usize)
                .copied()
                .unwrap_or(NONE)
        });
        match (a, b) {
            (NONE, NONE) => [previous_owner, previous_neighbour],
            (cell, NONE) | (NONE, cell) => [cell, previous_neighbour],
            (a, b) => [a.min(b), a.max(b)],
        }
    }
}

fn face_code(base: &[u8], target: &[u8], vertex_map: &[u8]) -> Result<u32> {
    let arity = base.len() / 4;
    if target.len() != base.len() {
        return Err(bad("matched face arity differs from its predictor"));
    }
    let first = word_at(vertex_map, word_at(target, 0) as usize);
    let second = word_at(vertex_map, word_at(target, 1) as usize);
    let start = (0..arity)
        .find(|&i| word_at(base, i) == first)
        .ok_or_else(|| bad("matched face has no rotation in its predictor"))?;
    let reverse = word_at(base, (start + 1) % arity) != second;
    if reverse && word_at(base, (start + arity - 1) % arity) != second {
        return Err(bad("matched face has no winding in its predictor"));
    }
    Ok((start as u32) << 1 | u32::from(reverse))
}

#[derive(Default)]
pub struct PayloadBytes {
    pub faces: u64,
    pub owner: u64,
    pub neighbour: u64,
}

pub fn encode(
    out: &mut Writer<impl Write>,
    pack: &mut Pack,
    predict: &Predictors<'_>,
    target: &Mesh,
    vertex_map: &[u8],
) -> Result<PayloadBytes> {
    let mut size = PayloadBytes::default();
    let mut codes = Vec::with_capacity(FACE_BLOCK);
    let mut literals = Vec::new();
    let mut owner = Vec::with_capacity(FACE_BLOCK);
    let mut neighbour = Vec::with_capacity(FACE_BLOCK);
    let mut face = 0;
    while face < target.faces.len() {
        codes.clear();
        literals.clear();
        owner.clear();
        neighbour.clear();
        let mut block_labels = 0;
        let mut previous = [0, 0];
        while face < target.faces.len() && codes.len() < FACE_BLOCK {
            let polygon = target.faces.at(face)?;
            let arity = polygon.len() / 4;
            if arity > WORD_LIMIT {
                return Err(bad(format!(
                    "face {face} exceeds the maximum supported arity"
                )));
            }
            if block_labels + arity > WORD_LIMIT {
                break;
            }
            block_labels += arity;
            let old_face = predict.face_map[face];
            let code = if old_face == NONE {
                literals.extend(
                    polygon
                        .chunks_exact(4)
                        .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap())),
                );
                arity as u32
            } else {
                face_code(
                    predict.base.faces.at(old_face as usize)?,
                    polygon,
                    vertex_map,
                )?
            };
            codes.push(code);
            let predicted = predict.incidence(face, previous[0], previous[1]);
            let actual = target.incidence.at(face);
            owner.push(actual[0].wrapping_sub(predicted[0]));
            previous[0] = actual[0];
            if face < target.incidence.internal {
                neighbour.push(actual[1].wrapping_sub(predicted[1]));
                previous[1] = actual[1];
            }
            face += 1;
        }
        out.u32(codes.len() as u32)?;
        size.faces += 4 + pack.words(out, &codes, false)?;
        size.faces += pack.words(out, &literals, true)?;
        size.owner += pack.words(out, &owner, false)?;
        size.neighbour += pack.words(out, &neighbour, false)?;
    }
    Ok(size)
}

type Output = BufWriter<File>;

fn put_words(out: &mut impl Write, words: &[u32]) -> Result<()> {
    #[cfg(target_endian = "little")]
    {
        // A u32 has no padding and byte alignment is weaker than word alignment. Borrow
        // the block as bytes for this write only; no word is modified or kept by the writer.
        let bytes = unsafe {
            std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), std::mem::size_of_val(words))
        };
        out.write_all(bytes)
    }
    #[cfg(target_endian = "big")]
    {
        for word in words {
            out.write_all(&word.to_le_bytes())?;
        }
        Ok(())
    }
}

struct HashedFile {
    file: File,
    hash: blake3::Hasher,
    written: u64,
}

impl HashedFile {
    fn new(file: File) -> Self {
        Self {
            file,
            hash: blake3::Hasher::new(),
            written: 0,
        }
    }

    fn identity(&self) -> Identity {
        Identity::measured(self.written, self.hash.finalize())
    }
}

impl Write for HashedFile {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let count = self.file.write(bytes)?;
        self.hash.update(&bytes[..count]);
        self.written += count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

struct OutputFiles {
    offsets: Output,
    labels: Output,
    owner: BufWriter<HashedFile>,
    neighbour: BufWriter<HashedFile>,
}

impl OutputFiles {
    fn create(dir: &Path, layout: &Layout, framing: &[&[u8]; 7]) -> Result<Self> {
        let create = |name| -> Result<File> {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dir.join(name))
        };
        let mut offsets = BufWriter::with_capacity(1 << 20, create("faces")?);
        let mut labels = OpenOptions::new().write(true).open(dir.join("faces"))?;
        // The two independently opened handles have their own seek positions. Write offsets and
        // polygon labels in one pass, without retaining either list or using a second large file.
        let label_start = framing[0].len() + (layout.faces + 1) * 4 + framing[1].len();
        labels.seek(SeekFrom::Start(label_start as u64))?;
        offsets.write_all(framing[0])?;
        offsets.write_all(&0_u32.to_le_bytes())?;
        let mut owner = BufWriter::with_capacity(1 << 20, HashedFile::new(create("owner")?));
        owner.write_all(framing[3])?;
        let mut neighbour =
            BufWriter::with_capacity(1 << 20, HashedFile::new(create("neighbour")?));
        neighbour.write_all(framing[5])?;
        Ok(Self {
            offsets,
            labels: BufWriter::with_capacity(1 << 20, labels),
            owner,
            neighbour,
        })
    }

    fn finish(mut self, layout: &Layout, framing: &[&[u8]; 7]) -> Result<[Identity; 2]> {
        self.offsets.write_all(framing[1])?;
        self.labels.write_all(framing[2])?;
        self.owner.write_all(framing[4])?;
        // Validated padding is all -1; only its length and raw enclosing framing are stored.
        let padding = [0xff; 64 * 1024];
        let mut remaining = (layout.neighbours - layout.internal) * 4;
        while remaining > 0 {
            let size = remaining.min(padding.len());
            self.neighbour.write_all(&padding[..size])?;
            remaining -= size;
        }
        self.neighbour.write_all(framing[6])?;
        self.offsets.flush()?;
        self.labels.flush()?;
        self.owner.flush()?;
        self.neighbour.flush()?;
        Ok([
            self.owner.get_ref().identity(),
            self.neighbour.get_ref().identity(),
        ])
    }
}

fn replay_face(out: &mut Vec<u32>, base: &[u8], code: u32, vertex_inverse: &[u32]) -> Result<()> {
    let arity = base.len() / 4;
    let start = (code >> 1) as usize;
    if start >= arity {
        return Err(bad(
            "topology patch face rotation exceeds its predictor arity",
        ));
    }
    let (before, after) = base.split_at(start * 4);
    let mut emit = |bytes: &[u8]| {
        let vertex = u32::from_le_bytes(bytes.try_into().unwrap());
        let target = vertex_inverse.get(vertex as usize).copied().unwrap_or(NONE);
        if target == NONE {
            return Err(bad(
                "topology patch matched face uses an unmapped baseline vertex",
            ));
        }
        out.push(target);
        Ok(())
    };
    if code & 1 != 0 {
        emit(&after[..4])?;
        before
            .chunks_exact(4)
            .rev()
            .chain(after[4..].chunks_exact(4).rev())
            .try_for_each(emit)
    } else {
        after
            .chunks_exact(4)
            .chain(before.chunks_exact(4))
            .try_for_each(emit)
    }
}

pub fn decode(
    input: &mut Reader<'_>,
    unpack: &mut Unpack,
    predict: &Predictors<'_>,
    layout: &Layout,
    vertex_inverse: &[u32],
    framing: &[&[u8]; 7],
    dir: &Path,
) -> Result<[Identity; 2]> {
    let mut out = OutputFiles::create(dir, layout, framing)?;
    let mut codes = Vec::with_capacity(FACE_BLOCK);
    let mut literals = Vec::new();
    let mut owner = Vec::with_capacity(FACE_BLOCK);
    let mut neighbour = Vec::with_capacity(FACE_BLOCK);
    let mut offsets = Vec::with_capacity(FACE_BLOCK);
    let mut labels = Vec::new();
    let mut label_count = 0;
    let mut face = 0;
    while face < layout.faces {
        let count = input.u32()? as usize;
        if count == 0 || count > FACE_BLOCK || count > layout.faces - face {
            return Err(bad("invalid topology face block count"));
        }
        codes.clear();
        literals.clear();
        owner.clear();
        neighbour.clear();
        offsets.clear();
        labels.clear();
        unpack.words(input, &mut codes, count, false)?;
        let mut literal_count = 0;
        for (&code, &old_face) in codes.iter().zip(&predict.face_map[face..face + count]) {
            if old_face == NONE {
                let arity = code as usize;
                if !(3..=WORD_LIMIT).contains(&arity) || literal_count + arity > WORD_LIMIT {
                    return Err(bad("invalid topology literal polygon count or arity"));
                }
                literal_count += arity;
            }
        }
        let internal_count = layout.internal.saturating_sub(face).min(count);
        unpack.words(input, &mut literals, literal_count, true)?;
        unpack.words(input, &mut owner, count, false)?;
        unpack.words(input, &mut neighbour, internal_count, false)?;
        let mut literal_start = 0;
        let mut block_labels = 0;
        let mut previous = [0, 0];
        for (i, code) in codes.iter().copied().enumerate() {
            let old_face = predict.face_map[face];
            let base_polygon = if old_face == NONE {
                None
            } else {
                Some(predict.base.faces.at(old_face as usize)?)
            };
            let arity = base_polygon.map_or(code as usize, |polygon| polygon.len() / 4);
            label_count += arity;
            block_labels += arity;
            if label_count > layout.labels || block_labels > WORD_LIMIT {
                return Err(bad("topology polygon labels exceed their declared bound"));
            }
            if let Some(polygon) = base_polygon {
                replay_face(&mut labels, polygon, code, vertex_inverse)?;
            } else {
                let end = literal_start + arity;
                for &vertex in &literals[literal_start..end] {
                    if vertex as usize >= layout.points {
                        return Err(bad("topology literal vertex label out of range"));
                    }
                    labels.push(vertex);
                }
                literal_start = end;
            }
            offsets.push(label_count as u32);
            let predicted = predict.incidence(face, previous[0], previous[1]);
            let actual_owner = owner[i].wrapping_add(predicted[0]);
            if actual_owner as usize >= layout.cells {
                return Err(bad("decoded owner label out of range"));
            }
            owner[i] = actual_owner;
            previous[0] = actual_owner;
            if i < internal_count {
                let actual_neighbour = neighbour[i].wrapping_add(predicted[1]);
                if actual_neighbour as usize >= layout.cells || actual_neighbour == actual_owner {
                    return Err(bad(
                        "decoded internal neighbour label out of range or equals owner",
                    ));
                }
                neighbour[i] = actual_neighbour;
                previous[1] = actual_neighbour;
            }
            face += 1;
        }
        put_words(&mut out.offsets, &offsets)?;
        put_words(&mut out.labels, &labels)?;
        put_words(&mut out.owner, &owner)?;
        put_words(&mut out.neighbour, &neighbour)?;
    }
    if label_count != layout.labels {
        return Err(bad(
            "decoded polygon label count does not match the topology patch",
        ));
    }
    input.finish()?;
    out.finish(layout, framing)
}
