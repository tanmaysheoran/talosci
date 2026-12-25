use super::blender_dna::Dna;
use crate::formats::container::compression::Wrapper;
use crate::formats::input::{padded_text, Budget, Bytes, Parse, Stop};
use crate::formats::metadata::BlenderMetadata;
use crate::formats::probe::{suffix_length, ProbeInput, Signal};
use crate::formats::registry::{FormatDescriptor, FormatReader, Input};
use crate::formats::report::{sanitize, Finding, Status, Verdict, WarningCode};

const MAGIC: &[u8] = b"BLENDER";
const NEWEST_LAYOUT: u32 = 1;
const TIME_CHECK_BLOCKS: u64 = 4_096;

pub static READER: FormatReader = FormatReader {
    version: 1,
    formats: &[FormatDescriptor {
        id: "native/blender",
        label: "Blender project",
        suffixes: &[".blend", ".blend#"],
    }],
    probe,
    inspect,
};

#[derive(Clone, Copy)]
struct Header {
    size: usize,
    version: u32,
    pointer: usize,
    big: bool,
    wide_blocks: bool,
}

struct Block<'a> {
    code: [u8; 4],
    structure: usize,
    body: &'a [u8],
}

fn number(raw: &[u8]) -> Option<u32> {
    let digits = raw.iter().all(u8::is_ascii_digit);
    std::str::from_utf8(raw)
        .ok()?
        .parse()
        .ok()
        .filter(|_| digits)
}

fn header(bytes: &[u8]) -> Option<Header> {
    let rest = bytes.strip_prefix(MAGIC)?;
    let order = |byte| match byte {
        b'v' => Some(false),
        b'V' => Some(true),
        _ => None,
    };
    let legacy = match rest.first()? {
        b'_' => Some(4),
        b'-' => Some(8),
        _ => None,
    };
    if let Some(pointer) = legacy {
        return Some(Header {
            size: 12,
            version: number(rest.get(2..5)?)?,
            pointer,
            big: order(*rest.get(1)?)?,
            wide_blocks: false,
        });
    }
    let size = number(rest.get(..2)?)? as usize;
    let layout = number(rest.get(3..5)?)?;
    (size == 17 && rest[2] == b'-' && layout == NEWEST_LAYOUT).then_some(())?;
    Some(Header {
        size,
        version: number(rest.get(6..10)?)?,
        pointer: 8,
        big: order(rest[5])?,
        wide_blocks: true,
    })
}

fn probe(input: &ProbeInput) -> Signal {
    if input.head.starts_with(MAGIC) {
        Signal::Plausible
    } else if Wrapper::detect(input.head).is_none() {
        Signal::Mismatch("the Blender file header is missing")
    } else if input.hinted {
        Signal::Plausible
    } else {
        Signal::Absent
    }
}

fn inspect(input: &Input, budget: &mut Budget) -> Parse<Verdict> {
    let wrapper = Wrapper::detect(input.bytes);
    let expanded = wrapper.map(|w| w.expand(input.bytes, budget)).transpose()?;
    let bytes = expanded.as_deref().unwrap_or(input.bytes);
    let Some(header) = header(bytes) else {
        if bytes.starts_with(MAGIC) {
            return Err(Stop::unsupported("unsupported Blender header layout"));
        }
        return Ok(Verdict::Rejected("the Blender file header is missing"));
    };
    let mut scan = Scan {
        header,
        blocks: Vec::new(),
        metadata: BlenderMetadata {
            compression: wrapper.map(Wrapper::name),
            backup: suffix_length(input.path, ".blend#").is_some(),
            pointer_bits: header.pointer as u32 * 8,
            big_endian: header.big,
            ..BlenderMetadata::default()
        },
        recorded: Vec::new(),
    };
    let result = scan
        .blocks(bytes, budget)
        .and_then(|()| scan.describe(budget));
    let mut status = Status::Ok;
    if let Err(stop) = result {
        budget.note(stop);
        status = Status::Partial;
    }
    if scan.metadata.text_datablocks > 0 {
        budget.warn(
            WarningCode::InertScript,
            "text datablocks may hold scripts and were not run",
        );
    }
    let references = input.resolve_all(scan.recorded, budget);
    let finding = Finding::new("native/blender", scan.metadata)
        .version(Some(release(header.version)))
        .status(status)
        .references(references);
    Ok(Verdict::Confirmed(finding))
}

fn release(version: u32) -> String {
    let (major, minor) = (version / 100, version % 100);
    if version < 300 {
        format!("{major}.{minor:02}")
    } else {
        format!("{major}.{minor}")
    }
}

struct Scan<'a> {
    header: Header,
    blocks: Vec<Block<'a>>,
    metadata: BlenderMetadata,
    recorded: Vec<(&'static str, String)>,
}

impl<'a> Scan<'a> {
    fn blocks(&mut self, bytes: &'a [u8], budget: &Budget) -> Parse<()> {
        let mut input = Bytes::with_order(bytes, self.header.big).at(self.header.size);
        loop {
            self.metadata.blocks += 1;
            if self.metadata.blocks % TIME_CHECK_BLOCKS == 0 {
                budget.check_time()?;
            }
            let raw = input.take(4)?;
            let code = [raw[0], raw[1], raw[2], raw[3]];
            let (structure, length) = if self.header.wide_blocks {
                let structure = input.size(4)?;
                input.skip(8)?;
                let length = input.size(8)?;
                input.skip(8)?;
                (structure, length)
            } else {
                let length = input.size(4)?;
                input.skip(self.header.pointer)?;
                let structure = input.size(4)?;
                input.skip(4)?;
                (structure, length)
            };
            if &code == b"ENDB" {
                return Ok(());
            }
            let body = input.take(length)?;
            if &code != b"DATA" {
                if self.blocks.len() == budget.limits.nodes {
                    return Err(Stop::limit("the Blender file has too many datablocks"));
                }
                self.blocks.push(Block {
                    code,
                    structure,
                    body,
                });
            }
        }
    }

    fn describe(&mut self, budget: &Budget) -> Parse<()> {
        let catalog = self.blocks.iter().find(|block| &block.code == b"DNA1");
        let catalog = catalog.ok_or_else(|| Stop::invalid("the structure catalog is missing"))?;
        let fields = Fields {
            dna: Dna::parse(catalog.body, self.header.big, self.header.pointer)?,
            big: self.header.big,
        };
        let limit = budget.limits.listed_items;
        for block in &self.blocks {
            let name = || fields.id_name(block);
            match &block.code {
                b"SC\0\0" => self.metadata.scenes.push(name, limit),
                b"OB\0\0" => self.metadata.objects.push(name, limit),
                b"ME\0\0" => self.metadata.meshes.push(name, limit),
                b"GR\0\0" => self.metadata.collections.push(name, limit),
                b"TX\0\0" => self.metadata.text_datablocks += 1,
                b"ID\0\0" => self.metadata.linked_datablocks += 1,
                b"GLOB" => {
                    self.metadata.subversion = fields.integer(block, "subversion");
                    let minimum = fields.integer(block, "minversion");
                    let minimum = minimum.and_then(|v| u32::try_from(v).ok());
                    self.metadata.minimum_version = minimum.filter(|v| *v > 0).map(release);
                }
                b"LI\0\0" => {
                    self.metadata.libraries += 1;
                    self.recorded.extend(fields.path(block, "blender_library"));
                }
                b"IM\0\0" => self.recorded.extend(fields.path(block, "image")),
                b"CF\0\0" => self.recorded.extend(fields.path(block, "cache")),
                b"SO\0\0" => self.recorded.extend(fields.path(block, "sound")),
                _ => {}
            }
        }
        Ok(())
    }
}

struct Fields<'a> {
    dna: Dna<'a>,
    big: bool,
}

impl Fields<'_> {
    fn slice<'b>(&self, block: &Block<'b>, path: &[&str]) -> Option<&'b [u8]> {
        let owner = self.dna.struct_name(block.structure)?;
        if block.body.len() < self.dna.size(owner)? {
            return None;
        }
        let (start, length) = self.dna.field(owner, path)?;
        block.body.get(start..start.checked_add(length)?)
    }

    fn id_name(&self, block: &Block) -> String {
        let raw = self.slice(block, &["id", "name"]);
        raw.and_then(|raw| raw.get(2..))
            .map(padded_text)
            .unwrap_or_default()
    }

    fn integer(&self, block: &Block, field: &str) -> Option<i64> {
        let raw = self.slice(block, &[field])?;
        let value = Bytes::with_order(raw, self.big).uint(raw.len()).ok()?;
        i64::try_from(value).ok()
    }

    fn path(&self, block: &Block, role: &'static str) -> Option<(&'static str, String)> {
        let raw = ["name", "filepath"]
            .iter()
            .find_map(|field| self.slice(block, &[field]))?;
        let end = raw.iter().position(|byte| *byte == 0)?;
        let path = String::from_utf8_lossy(&raw[..end]).into_owned();
        let path = path.strip_prefix("//").map(str::to_string).unwrap_or(path);
        (!sanitize(&path).is_empty()).then_some((role, path))
    }
}
