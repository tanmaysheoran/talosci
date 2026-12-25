use std::collections::BTreeMap;
use std::ops::Range;
use std::time::Duration;

use super::solidworks_blocks::{read, scan, Block, MARKER};
use crate::formats::container::cfb::{self, CompoundFile};
use crate::formats::container::xml::{decode, Event, Reader};
use crate::formats::input::{find, Budget, Limits, Parse};
use crate::formats::metadata::SolidWorksMetadata;
use crate::formats::probe::{ProbeInput, Signal};
use crate::formats::registry::{FormatDescriptor, FormatReader, Input};
use crate::formats::report::{sanitize, Finding, Status, Verdict, WarningCode};

const PART: &str = "native/solidworks-part";
const ASSEMBLY: &str = "native/solidworks-assembly";
const DRAWING: &str = "native/solidworks-drawing";
const VERSION_STORAGE: &str = "_MO_VERSION_";
const CUSTOM_PROPERTIES: &str = "docProps/custom.xml";
const DOCUMENT_STREAMS: &[&str] = &[
    "ISolidWorksInformation.xml",
    "swXmlContents",
    "SwDocContentMgr",
];
const MAX_PROPERTIES: usize = 256;

pub static READER: FormatReader = FormatReader {
    version: 1,
    formats: &[
        FormatDescriptor {
            id: PART,
            label: "SOLIDWORKS part",
            suffixes: &[".sldprt"],
        },
        FormatDescriptor {
            id: ASSEMBLY,
            label: "SOLIDWORKS assembly",
            suffixes: &[".sldasm"],
        },
        FormatDescriptor {
            id: DRAWING,
            label: "SOLIDWORKS drawing",
            suffixes: &[".slddrw"],
        },
    ],
    probe,
    inspect,
};

fn probe(input: &ProbeInput) -> Signal {
    if !input.hinted {
        return Signal::Absent;
    }
    let plausible = cfb::has_signature(input.head) || has_block_marker(input.head);
    Signal::when(plausible, "no known SOLIDWORKS container starts the file")
}

/// Whether the block container used by newer releases may start here.
pub fn has_block_marker(head: &[u8]) -> bool {
    find(head, MARKER).is_some()
}

/// Compressed stream ranges of a block container that names a document stream.
///
/// The result depends only on the bytes, so storage planning can rely on it.
pub fn block_payloads(bytes: &[u8], max_blocks: usize) -> Option<Vec<Range<usize>>> {
    let limits = Limits {
        archive_entries: max_blocks,
        wall_time: Duration::MAX,
        ..Limits::default()
    };
    let blocks = scan(bytes, is_document_stream, &Budget::new(&limits)).ok()?;
    (!blocks.is_empty()).then(|| blocks.iter().map(Block::payload).collect())
}

fn is_document_stream(name: &str) -> bool {
    let mut parts = name.split('/');
    let version = |part: &str| {
        let code = part.strip_prefix(VERSION_STORAGE);
        code.is_some_and(|code| !code.is_empty() && code.bytes().all(|b| b.is_ascii_digit()))
    };
    parts.any(|part| DOCUMENT_STREAMS.contains(&part) || version(part))
}

struct Contents {
    names: Vec<String>,
    root_class: Option<String>,
    properties: Option<Parse<Vec<u8>>>,
}

fn compound(bytes: &[u8], budget: &mut Budget) -> Parse<Contents> {
    let file = CompoundFile::open(bytes, budget)?;
    let custom = file
        .entries
        .iter()
        .find(|entry| entry.path == CUSTOM_PROPERTIES);
    Ok(Contents {
        names: file
            .entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect(),
        properties: custom.map(|entry| file.read(entry, budget)),
        root_class: Some(file.root_class.clone()),
    })
}

fn blocks(bytes: &[u8], budget: &mut Budget) -> Parse<Contents> {
    let blocks: Vec<Block> = scan(bytes, is_document_stream, budget)?;
    let proof = blocks
        .iter()
        .filter(|block| is_document_stream(&block.name));
    let proof = proof.min_by_key(|block| block.size);
    let verified = proof.is_some_and(|block| read(bytes, block, budget).is_ok());
    let custom = blocks.iter().find(|block| block.name == CUSTOM_PROPERTIES);
    let names = blocks.iter().filter(|_| verified);
    Ok(Contents {
        names: names.map(|block| block.name.clone()).collect(),
        root_class: None,
        properties: custom.map(|block| read(bytes, block, budget)),
    })
}

fn inspect(input: &Input, budget: &mut Budget) -> Parse<Verdict> {
    let (container, contents) = if cfb::has_signature(input.bytes) {
        ("compound_file", compound(input.bytes, budget)?)
    } else {
        ("block_container", blocks(input.bytes, budget)?)
    };
    if !contents.names.iter().any(|name| is_document_stream(name)) {
        return Ok(Verdict::Rejected(
            "the container has no SOLIDWORKS document streams",
        ));
    }
    let (format_id, role) = if input.hinted(ASSEMBLY) {
        (ASSEMBLY, "assembly")
    } else if input.hinted(DRAWING) {
        (DRAWING, "drawing")
    } else {
        (PART, "part")
    };
    let mut metadata = SolidWorksMetadata {
        container,
        role,
        root_class: contents.root_class,
        ..SolidWorksMetadata::default()
    };
    for name in &contents.names {
        let base = name.rsplit('/').next().unwrap_or_default();
        metadata.has_preview |= base.starts_with("Preview");
        let configuration = name.strip_prefix("Contents/Config-");
        if configuration.is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit())) {
            metadata.configuration_streams += 1;
        }
        let codes = name
            .split('/')
            .filter_map(|part| part.strip_prefix(VERSION_STORAGE));
        metadata
            .save_versions
            .extend(codes.filter_map(|code| code.parse::<u32>().ok()));
        let limit = budget.limits.listed_items;
        metadata.streams.push(|| sanitize(name), limit);
    }
    metadata.save_versions.sort_unstable();
    metadata.save_versions.dedup();
    if let Some(raw) = contents.properties {
        let parsed = raw.and_then(|raw| custom_properties(&raw, budget));
        metadata.custom_properties = budget.keep(parsed).unwrap_or_default();
    }
    budget.warn(
        WarningCode::ProviderMissing,
        "document type, configurations, referenced files and geometry need a SOLIDWORKS reader",
    );
    let version = metadata.save_versions.last().map(u32::to_string);
    let finding = Finding::new(format_id, metadata)
        .version(version)
        .status(Status::Partial);
    Ok(Verdict::Candidate(finding))
}

fn custom_properties(raw: &[u8], budget: &Budget) -> Parse<BTreeMap<String, String>> {
    let text = decode(raw)?;
    let mut reader = Reader::new(&text);
    let mut properties = BTreeMap::new();
    let mut current = None;
    while let Some(event) = reader.next(budget)? {
        match &event {
            Event::Start { name, .. } if name.rsplit(':').next() == Some("property") => {
                current = event.attribute("name").map(sanitize);
            }
            Event::Text(value) => {
                if let Some(name) = current.take() {
                    if properties.len() < MAX_PROPERTIES {
                        properties.insert(name, sanitize(value));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(properties)
}
