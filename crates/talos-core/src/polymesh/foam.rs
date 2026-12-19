use std::fs::{self, File};
use std::io;
use std::ops::Range;
use std::path::Path;

use memmap2::Mmap;

pub type Result<T> = io::Result<T>;
pub const NONE: u32 = u32::MAX;

pub fn bad(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub fn mmap(path: &Path) -> Result<Mmap> {
    let file = File::open(path)?;
    map_file(&file, path)
}

fn map_file(file: &File, path: &Path) -> Result<Mmap> {
    // The experiment only reads completed input files; they must not be modified during the run.
    unsafe { Mmap::map(file) }.map_err(|error| bad(format!("{}: {error}", path.display())))
}

pub fn word_at(bytes: &[u8], index: usize) -> u32 {
    let start = 4 * index;
    u32::from_le_bytes(bytes[start..start + 4].try_into().unwrap())
}

pub struct Bits(Vec<u64>);

impl Bits {
    pub fn new(len: usize) -> Self {
        Self(vec![0; len.div_ceil(64)])
    }

    pub fn get(&self, index: usize) -> bool {
        self.0[index / 64] & (1 << (index % 64)) != 0
    }

    /// Insert a bit, returning whether it was already set.
    pub fn insert(&mut self, index: usize) -> bool {
        let was_set = self.get(index);
        self.0[index / 64] |= 1 << (index % 64);
        was_set
    }
}

struct Tokens<'a> {
    rest: &'a [u8],
}

impl<'a> Tokens<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    fn whitespace(&mut self) -> Result<()> {
        loop {
            self.rest = self.rest.trim_ascii_start();
            if let Some(comment) = self.rest.strip_prefix(b"//") {
                self.rest = &comment[comment
                    .iter()
                    .position(|&b| b == b'\n')
                    .unwrap_or(comment.len())..];
            } else if let Some(comment) = self.rest.strip_prefix(b"/*") {
                let end = comment
                    .windows(2)
                    .position(|pair| pair == b"*/")
                    .ok_or_else(|| bad("unterminated comment"))?;
                self.rest = &comment[end + 2..];
            } else {
                return Ok(());
            }
        }
    }

    fn token(&mut self) -> Result<&'a str> {
        self.whitespace()?;
        let Some(&first) = self.rest.first() else {
            return Err(bad("unexpected end of file"));
        };
        let (start, end, advance) = if b"{}();[]".contains(&first) {
            (0, 1, 1)
        } else if first == b'"' {
            let end = self.rest[1..]
                .iter()
                .position(|&b| b == b'"')
                .ok_or_else(|| bad("unterminated quoted string"))?
                + 1;
            (1, end, end + 1)
        } else {
            let end = self
                .rest
                .iter()
                .position(|b| b.is_ascii_whitespace() || b"{}();[]".contains(b))
                .unwrap_or(self.rest.len());
            (0, end, end)
        };
        let token = std::str::from_utf8(&self.rest[start..end])
            .map_err(|_| bad("expected ASCII OpenFOAM metadata"))?;
        self.rest = &self.rest[advance..];
        Ok(token)
    }

    fn expect(&mut self, expected: &str) -> Result<()> {
        let actual = self.token()?;
        if actual == expected {
            Ok(())
        } else {
            Err(bad(format!("expected {expected:?}, got {actual:?}")))
        }
    }

    fn count(&mut self) -> Result<usize> {
        let text = self.token()?;
        let n: usize = text
            .parse()
            .map_err(|_| bad(format!("invalid list count {text:?}")))?;
        if n > i32::MAX as usize {
            return Err(bad("list count exceeds supported signed 32-bit labels"));
        }
        Ok(n)
    }

    fn open_list(&mut self) -> Result<usize> {
        let n = self.count()?;
        self.expect("(")?;
        Ok(n)
    }

    fn binary_end(&mut self) -> Result<()> {
        self.expect(")")?;
        self.end()
    }

    fn end(&mut self) -> Result<()> {
        self.whitespace()?;
        if !self.rest.is_empty() {
            return Err(bad("unexpected trailing bytes"));
        }
        Ok(())
    }
}

#[derive(Default)]
struct Header<'a> {
    class: &'a str,
    format: &'a str,
    arch: Option<&'a str>,
    note: Option<&'a str>,
    object: &'a str,
}

fn header<'a>(
    tokens: &mut Tokens<'a>,
    object: &str,
    allowed_classes: &[&str],
) -> Result<Header<'a>> {
    tokens.expect("FoamFile")?;
    tokens.expect("{")?;
    let mut header = Header::default();
    loop {
        let key = tokens.token()?;
        if key == "}" {
            break;
        }
        let value = tokens.token()?;
        tokens.expect(";")?;
        match key {
            "class" => header.class = value,
            "arch" => header.arch = Some(value),
            "format" => header.format = value,
            "note" => header.note = Some(value),
            "object" => header.object = value,
            _ => {}
        }
    }
    if header.object != object || !allowed_classes.contains(&header.class) {
        return Err(bad(format!(
            "unsupported object/class {}/{} for {object}",
            header.object, header.class
        )));
    }
    if let Some(arch) = header.arch {
        for field in arch.split(';').map(str::trim) {
            if !matches!(field, "LSB" | "label=32" | "scalar=64") {
                return Err(bad(format!("unsupported OpenFOAM arch {arch:?}")));
            }
        }
    }
    Ok(header)
}

fn binary_header<'a>(
    tokens: &mut Tokens<'a>,
    object: &str,
    allowed_classes: &[&str],
) -> Result<Header<'a>> {
    let header = header(tokens, object, allowed_classes)?;
    if header.format != "binary" {
        return Err(bad(format!(
            "unsupported {} format {:?}",
            object, header.format
        )));
    }
    Ok(header)
}

fn take_binary<'a>(tokens: &mut Tokens<'a>, count: usize, width: usize) -> Result<&'a [u8]> {
    let len = count
        .checked_mul(width)
        .ok_or_else(|| bad("binary payload length overflows"))?;
    let (data, rest) = tokens
        .rest
        .split_at_checked(len)
        .ok_or_else(|| bad("truncated binary payload"))?;
    tokens.rest = rest;
    Ok(data)
}

fn path_error(path: &Path, error: io::Error) -> io::Error {
    bad(format!("{}: {error}", path.display()))
}

fn points_count(path: &Path) -> Result<usize> {
    // Computing the payload range and reading the terminator does not touch the point data.
    let map = mmap(path)?;
    Ok(points_payload(&map, path)?.len() / 24)
}

pub fn points_payload<'a>(map: &'a [u8], path: &Path) -> Result<&'a [u8]> {
    let parse = || {
        let mut tokens = Tokens::new(map);
        binary_header(&mut tokens, "points", &["vectorField", "pointField"])?;
        let count = tokens.open_list()?;
        let data = take_binary(&mut tokens, count, 24)?;
        tokens.binary_end()?;
        Ok(data)
    };
    parse().map_err(|error| path_error(path, error))
}

pub struct Patch {
    pub name: String,
    pub start: usize,
    pub count: usize,
}

fn boundary(path: &Path) -> Result<Vec<Patch>> {
    let bytes = fs::read(path)?;
    let parse = || {
        let mut tokens = Tokens::new(&bytes);
        let header = header(&mut tokens, "boundary", &["polyBoundaryMesh"])?;
        if !matches!(header.format, "ascii" | "binary") {
            return Err(bad("unsupported boundary format"));
        }
        let count = tokens.open_list()?;
        let mut patches = Vec::<Patch>::new();
        for _ in 0..count {
            let name = tokens.token()?.to_owned();
            tokens.expect("{")?;
            let mut start = None;
            let mut n_faces = None;
            loop {
                match tokens.token()? {
                    "}" => break,
                    "startFace" => start = Some(tokens.count()?),
                    "nFaces" => n_faces = Some(tokens.count()?),
                    _ => {
                        // Skip unused scalar/list entries, including e.g. inGroups.
                        while tokens.token()? != ";" {}
                        continue;
                    }
                }
                tokens.expect(";")?;
            }
            let start = start.ok_or_else(|| bad(format!("patch {name} has no startFace")))?;
            let count = n_faces.ok_or_else(|| bad(format!("patch {name} has no nFaces")))?;
            if patches.last().is_some_and(|p| p.start + p.count != start)
                || patches.iter().any(|p| p.name == name)
            {
                return Err(bad(format!(
                    "noncontiguous or duplicate boundary patch {name}"
                )));
            }
            patches.push(Patch { name, start, count });
        }
        tokens.binary_end()?;
        Ok(patches)
    };
    parse().map_err(|error| path_error(path, error))
}

struct Words {
    map: Mmap,
    range: Range<usize>,
}

impl Words {
    fn as_bytes(&self) -> &[u8] {
        &self.map[self.range.clone()]
    }

    fn at(&self, index: usize) -> u32 {
        word_at(self.as_bytes(), index)
    }

    fn len(&self) -> usize {
        self.range.len() / 4
    }
}

fn byte_range(map: &[u8], data: &[u8]) -> Range<usize> {
    let start = data.as_ptr() as usize - map.as_ptr() as usize;
    start..start + data.len()
}

pub struct Faces {
    #[cfg(all(target_os = "linux", feature = "polymesh-readahead"))]
    file: File,
    offsets: Range<usize>,
    labels: Words,
}

impl Faces {
    /// Unaligned little-endian word arrays, excluding OpenFOAM framing.
    pub(super) fn compact(&self) -> (&[u8], &[u8]) {
        (
            &self.labels.map[self.offsets.clone()],
            self.labels.as_bytes(),
        )
    }

    pub fn framing(&self) -> [&[u8]; 3] {
        let bytes = &self.labels.map;
        [
            &bytes[..self.offsets.start],
            &bytes[self.offsets.end..self.labels.range.start],
            &bytes[self.labels.range.end..],
        ]
    }

    pub fn label_count(&self) -> usize {
        self.labels.len()
    }

    fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let map = map_file(&file, path)?;
        let parse = || {
            let mut tokens = Tokens::new(&map);
            binary_header(&mut tokens, "faces", &["faceCompactList"])?;
            let count = tokens.open_list()?;
            let offsets = take_binary(&mut tokens, count, 4)?;
            tokens.expect(")")?;
            let n_labels = tokens.open_list()?;
            let labels = take_binary(&mut tokens, n_labels, 4)?;
            tokens.binary_end()?;
            if count == 0
                || word_at(offsets, 0) != 0
                || word_at(offsets, count - 1) as usize != n_labels
            {
                return Err(bad(
                    "compact face offsets must start at zero and end at the label count",
                ));
            }
            Ok((byte_range(&map, offsets), byte_range(&map, labels)))
        };
        let (offsets, range) = parse().map_err(|error| path_error(path, error))?;
        Ok(Self {
            #[cfg(all(target_os = "linux", feature = "polymesh-readahead"))]
            file,
            offsets,
            labels: Words { map, range },
        })
    }

    /// Warm both disjoint byte streams of the next sequential face batch.
    /// Avoid whole-file hints: the two DrivAer faces files alone exceed 8 GB.
    pub(super) fn prefetch(&self, first: usize, count: usize) {
        #[cfg(all(target_os = "linux", feature = "polymesh-readahead"))]
        {
            use rustix::fs::{fadvise, Advice};
            use std::num::NonZeroU64;

            if first >= self.len() || self.labels.map.len() < 64 << 20 {
                return;
            }
            let last = (first + count).min(self.len());
            let warm = |start: usize, end: usize| {
                // WILLNEED can be capped by the kernel's device read-ahead window.
                const WINDOW: usize = 256 << 10;
                for offset in (start..end.min(start + (32 << 20))).step_by(WINDOW) {
                    let len = NonZeroU64::new((end - offset).min(WINDOW) as u64);
                    let _ = fadvise(&self.file, offset as u64, len, Advice::WillNeed);
                }
            };
            warm(
                self.offsets.start + first * 4,
                self.offsets.start + (last + 1) * 4,
            );
            let offsets = &self.labels.map[self.offsets.clone()];
            let start = word_at(offsets, first) as usize;
            let end = word_at(offsets, last) as usize;
            if start < end && end <= self.label_count() {
                warm(
                    self.labels.range.start + start * 4,
                    self.labels.range.start + end * 4,
                );
            }
        }
        #[cfg(not(all(target_os = "linux", feature = "polymesh-readahead")))]
        let _ = (first, count);
    }

    pub fn len(&self) -> usize {
        self.offsets.len() / 4 - 1
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn at(&self, face: usize) -> Result<&[u8]> {
        let offsets = &self.labels.map[self.offsets.clone()];
        let start = word_at(offsets, face) as usize;
        let end = word_at(offsets, face + 1) as usize;
        self.labels
            .as_bytes()
            .get(start * 4..end * 4)
            .filter(|labels| labels.len() >= 12)
            .ok_or_else(|| {
                bad(format!(
                    "face {face}: invalid compact offsets {start}..{end}"
                ))
            })
    }
}

fn note_cells(note: Option<&str>) -> Result<Option<usize>> {
    let mut pairs = note.unwrap_or("").split_ascii_whitespace();
    while let Some(word) = pairs.next() {
        if let Some(after) = word.strip_prefix("nCells:") {
            let value = if after.is_empty() {
                pairs.next().unwrap_or("")
            } else {
                after
            };
            return Ok(Some(value.trim_end_matches([',', ';']).parse().map_err(
                |_| bad(format!("invalid nCells note value {value:?}")),
            )?));
        }
    }
    Ok(None)
}

fn labels(path: &Path, object: &str) -> Result<(Words, Option<usize>)> {
    let map = mmap(path)?;
    let parse = || {
        let mut tokens = Tokens::new(&map);
        let header = binary_header(&mut tokens, object, &["labelList", "labelIOList"])?;
        let n_cells = note_cells(header.note)?;
        let count = tokens.open_list()?;
        let data = take_binary(&mut tokens, count, 4)?;
        tokens.binary_end()?;
        Ok((byte_range(&map, data), n_cells))
    };
    let (range, n_cells) = parse().map_err(|error| path_error(path, error))?;
    Ok((Words { map, range }, n_cells))
}

pub struct Incidence {
    owner: Words,
    neighbour: Words,
    pub internal: usize,
    pub degree: Vec<u32>,
    cell_count: usize,
}

impl Incidence {
    pub(super) fn endpoints(&self) -> (&[u8], &[u8]) {
        (
            self.owner.as_bytes(),
            &self.neighbour.as_bytes()[..self.internal * 4],
        )
    }

    pub fn label_framing(&self) -> [[&[u8]; 2]; 2] {
        [&self.owner, &self.neighbour].map(|words| {
            [
                &words.map[..words.range.start],
                &words.map[words.range.end..],
            ]
        })
    }

    pub fn neighbour_count(&self) -> usize {
        self.neighbour.len()
    }

    fn open(dir: &Path, n_faces: usize, internal: usize, need_degrees: bool) -> Result<Self> {
        let (owner, owner_cells) = labels(&dir.join("owner"), "owner")?;
        let (neighbour, neighbour_cells) = labels(&dir.join("neighbour"), "neighbour")?;
        if let (Some(owner_cells), Some(neighbour_cells)) = (owner_cells, neighbour_cells) {
            if owner_cells != neighbour_cells {
                return Err(bad("owner and neighbour declare different cell counts"));
            }
        }
        let (degree, cell_count) = validate_incidence(
            &owner,
            &neighbour,
            n_faces,
            internal,
            owner_cells.or(neighbour_cells),
            need_degrees,
        )?;
        tracing::debug!(
            "{}: owner={} neighbour={} internal={} boundary neighbour padding={} cells={} owner_note={owner_cells:?} neighbour_note={neighbour_cells:?}",
            dir.display(), owner.len(), neighbour.len(), internal, neighbour.len() - internal, cell_count
        );
        Ok(Self {
            owner,
            neighbour,
            internal,
            degree,
            cell_count,
        })
    }

    pub fn at(&self, face: usize) -> [u32; 2] {
        [
            self.owner.at(face),
            if face < self.internal {
                self.neighbour.at(face)
            } else {
                NONE
            },
        ]
    }

    pub(super) fn cell_count(&self) -> usize {
        self.cell_count
    }
}

fn validate_incidence(
    owner: &Words,
    neighbour: &Words,
    n_faces: usize,
    internal: usize,
    declared: Option<usize>,
    need_degrees: bool,
) -> Result<(Vec<u32>, usize)> {
    if owner.len() != n_faces
        || internal > n_faces
        || (neighbour.len() != internal && neighbour.len() != n_faces)
    {
        return Err(bad(format!("list counts disagree with mesh: faces={n_faces}, internal={internal}, owner={}, neighbour={}", owner.len(), neighbour.len())));
    }
    let cell_count = declared.unwrap_or_else(|| {
        (0..n_faces)
            .map(|face| owner.at(face))
            .chain((0..internal).map(|face| neighbour.at(face)))
            .max()
            .map_or(0, |max| max as usize + 1)
    });
    if cell_count > n_faces + internal {
        return Err(bad("cell count exceeds the number of face endpoints"));
    }
    let mut degree = if need_degrees {
        vec![0_u32; cell_count]
    } else {
        Vec::new()
    };
    let mut seen = (!need_degrees).then(|| Bits::new(cell_count));
    let mut observed = 0;
    let mut register = |cell| {
        if let Some(seen) = &mut seen {
            observed += usize::from(!seen.insert(cell));
        } else {
            degree[cell] += 1;
        }
    };
    for face in 0..n_faces {
        let own = owner.at(face) as usize;
        if own >= cell_count {
            return Err(bad(format!("face {face}: invalid owner {own}")));
        }
        register(own);
        if face < internal {
            let nei = neighbour.at(face) as usize;
            if nei >= cell_count || own == nei {
                return Err(bad(format!(
                    "face {face}: invalid neighbour {nei} for owner {own}"
                )));
            }
            register(nei);
        } else if neighbour.len() == n_faces && neighbour.at(face) != NONE {
            return Err(bad(format!(
                "face {face}: padded boundary neighbour must be -1"
            )));
        }
    }
    if if need_degrees {
        degree.contains(&0)
    } else {
        observed != cell_count
    } {
        return Err(bad(
            "cell labels are not dense or disagree with the declared cell count",
        ));
    }
    Ok((degree, cell_count))
}

pub struct Mesh {
    pub faces: Faces,
    pub patches: Vec<Patch>,
    pub incidence: Incidence,
    pub n_points: usize,
}

impl Mesh {
    pub fn open(dir: &Path) -> Result<Self> {
        Self::open_with_degrees(dir, true)
    }

    /// Validate incidence with a bitset when the caller doesn't need cell degrees.
    pub(crate) fn open_for_decode(dir: &Path) -> Result<Self> {
        Self::open_with_degrees(dir, false)
    }

    fn open_with_degrees(dir: &Path, need_degrees: bool) -> Result<Self> {
        let n_points = points_count(&dir.join("points"))?;
        let faces = Faces::open(&dir.join("faces"))?;
        let patches = boundary(&dir.join("boundary"))?;
        let internal = patches.first().map_or(faces.len(), |p| p.start);
        if patches
            .last()
            .is_some_and(|p| p.start + p.count != faces.len())
        {
            return Err(bad(format!(
                "{}: boundary patches do not end at face count {}",
                dir.display(),
                faces.len()
            )));
        }
        let incidence = Incidence::open(dir, faces.len(), internal, need_degrees)
            .map_err(|error| path_error(dir, error))?;
        Ok(Self {
            faces,
            patches,
            incidence,
            n_points,
        })
    }

    pub fn patch(&self, face: usize) -> Option<&str> {
        if face < self.incidence.internal {
            return None;
        }
        let index = self.patches.partition_point(|p| p.start + p.count <= face);
        Some(&self.patches[index].name)
    }
}

pub fn vertex_map(path: &Path, base: usize, target: usize) -> Result<(Mmap, usize, usize)> {
    let map = mmap(path)?;
    if map.len() != target * 4 {
        return Err(bad(format!(
            "{}: expected {} map bytes, got {}",
            path.display(),
            target * 4,
            map.len()
        )));
    }
    let mut seen = Bits::new(base);
    let mut paired = 0;
    let mut same_index = 0;
    for target in 0..target {
        let label = word_at(&map, target);
        if label == NONE {
            continue;
        }
        let base_label = label as usize;
        if base_label >= base || seen.insert(base_label) {
            return Err(bad(format!(
                "{}: target vertex {target} has invalid or reused baseline vertex {label}",
                path.display()
            )));
        }
        paired += 1;
        same_index += usize::from(target == base_label);
    }
    Ok((map, paired, same_index))
}
