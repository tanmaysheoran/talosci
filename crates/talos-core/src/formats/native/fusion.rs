use std::collections::BTreeSet;

use crate::formats::container::zip::{has_signature, Archive};
use crate::formats::input::{Budget, Bytes, Parse, Stop};
use crate::formats::metadata::{FusionArchiveMetadata, FusionMetadata};
use crate::formats::probe::{ProbeInput, Signal};
use crate::formats::references::Reference;
use crate::formats::registry::{FormatDescriptor, FormatReader, Input};
use crate::formats::report::{sanitize, Finding, Status, Verdict, WarningCode};

const DESIGN: &str = "native/fusion-design";
const ARCHIVE: &str = "native/fusion-archive";
const STREAM_PAIR: [&str; 2] = ["BulkStream.dat", "MetaStream.dat"];
const KERNEL_MAGIC: &[u8] = b"ASM BinaryFile";

pub static READER: FormatReader = FormatReader {
    version: 1,
    formats: &[
        FormatDescriptor {
            id: DESIGN,
            label: "Autodesk Fusion design",
            suffixes: &[".f3d"],
        },
        FormatDescriptor {
            id: ARCHIVE,
            label: "Autodesk Fusion distributed design",
            suffixes: &[".f3z"],
        },
    ],
    probe,
    inspect,
};

fn probe(input: &ProbeInput) -> Signal {
    Signal::when(
        has_signature(input.head),
        "the Fusion archive signature is missing",
    )
}

fn inspect(input: &Input, budget: &mut Budget) -> Parse<Verdict> {
    let archive = Archive::open(input.bytes, budget)?;
    if let Some(finding) = design(&archive, budget)? {
        return Ok(Verdict::Confirmed(finding));
    }
    if archive.files().any(|member| is_design(&member.name)) {
        return package(input, &archive, budget);
    }
    Ok(Verdict::Rejected(
        "the archive has no Fusion manifest and design streams",
    ))
}

fn is_design(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".f3d")
}

fn design_streams(archive: &Archive) -> Vec<String> {
    let folders = |file: &str| -> BTreeSet<&str> {
        let names = archive.files().map(|member| member.name.as_str());
        names
            .filter_map(|name| name.strip_suffix(file)?.strip_suffix('/'))
            .collect()
    };
    let [bulk, meta] = STREAM_PAIR.map(folders);
    bulk.intersection(&meta)
        .map(|folder| sanitize(folder))
        .collect()
}

fn design(archive: &Archive, budget: &mut Budget) -> Parse<Option<Finding>> {
    let streams = design_streams(archive);
    if archive.file("Manifest.dat").is_none() || streams.is_empty() {
        return Ok(None);
    }
    let bodies: Vec<_> = archive
        .files()
        .filter(|member| {
            let name = member.name.to_ascii_lowercase();
            name.contains(".blobparts/") && (name.ends_with(".smb") || name.ends_with(".smbh"))
        })
        .collect();
    let mut kernel = None;
    if let Some(body) = bodies.iter().min_by_key(|member| member.size) {
        let data = archive.read(body, budget);
        kernel = budget.keep(data).and_then(|data| kernel_release(&data));
    }
    budget.warn(
        WarningCode::ProviderMissing,
        "components, parameters and cloud references need a Fusion reader",
    );
    let previews = archive.files().filter(|member| {
        let name = member.name.to_ascii_lowercase();
        name.starts_with("previews/") || name.contains("/previews/")
    });
    let metadata = FusionMetadata {
        archive_entries: archive.members.len() as u64,
        expanded_bytes: archive.expanded_size(),
        previews: previews.count() as u64,
        brep_blobs: bodies.len() as u64,
        design_streams: streams
            .into_iter()
            .take(budget.limits.listed_items)
            .collect(),
        kernel,
    };
    let finding = Finding::new(DESIGN, metadata).status(Status::Partial);
    Ok(Some(finding))
}

fn kernel_release(body: &[u8]) -> Option<String> {
    let width = match body.strip_prefix(KERNEL_MAGIC)?.first()? {
        b'4' => 4,
        b'8' => 8,
        _ => return None,
    };
    let mut input = Bytes::little(body).at(KERNEL_MAGIC.len() + 1 + 4 * width);
    let mut texts = Vec::new();
    for _ in 0..2 {
        if input.u8().ok()? != 7 {
            return None;
        }
        let length = usize::from(input.u8().ok()?);
        texts.push(sanitize(&String::from_utf8_lossy(input.take(length).ok()?)));
    }
    Some(texts.pop().unwrap_or_default()).filter(|text| !text.is_empty())
}

fn package(input: &Input, archive: &Archive, budget: &mut Budget) -> Parse<Verdict> {
    if budget.limits.archive_layers < 2 {
        return Err(Stop::limit(
            "packaged designs exceed the archive layer limit",
        ));
    }
    let mut metadata = FusionArchiveMetadata {
        archive_entries: archive.members.len() as u64,
        expanded_bytes: archive.expanded_size(),
        ..FusionArchiveMetadata::default()
    };
    let mut references = Vec::new();
    let mut status = Status::Partial;
    for member in archive.files().filter(|member| is_design(&member.name)) {
        let limit = budget.limits.listed_items;
        metadata.designs.push(|| sanitize(&member.name), limit);
        if references.len() < budget.limits.references {
            references.push(Reference::embedded("fusion_design", &member.name));
        }
        let data = match archive.read(member, budget) {
            Err(Stop::Limit(message)) => {
                budget.note(Stop::Limit(message));
                break;
            }
            data => budget.keep(data),
        };
        let verified = data.and_then(|data| {
            let nested = Archive::open(&data, budget);
            let nested = budget.keep(nested)?;
            let named = nested.file("Manifest.dat").is_some();
            (named && !design_streams(&nested).is_empty()).then_some(())
        });
        match verified {
            Some(()) => metadata.verified_designs += 1,
            None => status = Status::Invalid,
        }
    }
    if metadata.verified_designs == 0 {
        return Ok(Verdict::Rejected(
            "the packaged designs are not Fusion designs",
        ));
    }
    if metadata.designs.total == 1 {
        metadata.root_design = metadata.designs.items.first().cloned();
    } else {
        budget.warn(
            WarningCode::Ambiguous,
            "several packaged designs could be the root, so none is selected",
        );
    }
    budget.warn(
        WarningCode::ProviderMissing,
        "links between packaged designs need a Fusion reader",
    );
    let finding = Finding::new(ARCHIVE, metadata)
        .status(status)
        .references(references);
    Ok(if input.hinted(ARCHIVE) {
        Verdict::Confirmed(finding)
    } else {
        Verdict::Candidate(finding)
    })
}

#[cfg(test)]
mod tests {
    use super::kernel_release;

    #[test]
    fn kernel_header_reads_only_declared_strings() {
        for (magic, width) in [("ASM BinaryFile4", 4), ("ASM BinaryFile8", 8)] {
            let mut body = magic.as_bytes().to_vec();
            body.extend(vec![0; 4 * width]);
            body.extend(b"\x07\x04Neut\x07\x0bASM 227.5.0rest");
            assert_eq!(kernel_release(&body).as_deref(), Some("ASM 227.5.0"));
            assert_eq!(kernel_release(&body[..body.len() - 12]), None);
        }
        assert_eq!(kernel_release(b"ACIS BinaryFile"), None);
    }
}
