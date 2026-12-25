use std::collections::{BTreeMap, BTreeSet};

use crate::formats::container::compression::Wrapper;
use crate::formats::container::xml::{decode, Event, Reader};
use crate::formats::container::zip::{has_signature, Archive};
use crate::formats::input::{Budget, Parse};
use crate::formats::metadata::{WorkbenchArchiveMetadata, WorkbenchMetadata};
use crate::formats::probe::{ProbeInput, Signal};
use crate::formats::references::{EntryKind, Reference, ReferenceState};
use crate::formats::registry::{name_candidates, FormatDescriptor, FormatReader, Input};
use crate::formats::report::{sanitize, Finding, Status, Verdict, WarningCode};

const PROJECT: &str = "ansys/workbench-project";
const ARCHIVE: &str = "ansys/workbench-project-archive";
const MAX_KEYS: usize = 128;
const RELEASE_KEY: &str = "framework-build-version";
const RESULT_SUFFIXES: &[&str] = &[
    ".rst", ".rth", ".rmg", ".res", ".dat.h5", ".dat", ".dat.gz", ".trn",
];

pub static READER: FormatReader = FormatReader {
    version: 1,
    formats: &[
        FormatDescriptor {
            id: PROJECT,
            label: "Ansys Workbench project",
            suffixes: &[".wbpj"],
        },
        FormatDescriptor {
            id: ARCHIVE,
            label: "Ansys Workbench project archive",
            suffixes: &[".wbpz"],
        },
    ],
    probe,
    inspect,
};

fn probe(input: &ProbeInput) -> Signal {
    if has_signature(input.head) {
        return Signal::Plausible;
    }
    let name = input.name.to_ascii_lowercase();
    if name.ends_with(".wbpj") && !input.head.is_empty() {
        Signal::Plausible
    } else {
        Signal::Mismatch("the Workbench archive signature is missing")
    }
}

fn inspect(input: &Input, budget: &mut Budget) -> Parse<Verdict> {
    if input.hinted(PROJECT) {
        return project(input, budget);
    }
    let archive = Archive::open(input.bytes, budget)?;
    packaged(&archive, budget)
}

fn encoding(bytes: &[u8]) -> &'static str {
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if text.trim_ascii_start().starts_with(b"<") || bytes.starts_with(b"\xff\xfe<") {
        "xml"
    } else if has_signature(bytes) {
        "zip"
    } else if Wrapper::detect(bytes) == Some(Wrapper::Gzip) {
        "gzip"
    } else {
        "opaque"
    }
}

fn read_project(bytes: &[u8], budget: &mut Budget) -> WorkbenchMetadata {
    let mut metadata = WorkbenchMetadata {
        container_encoding: encoding(bytes),
        ..WorkbenchMetadata::default()
    };
    if metadata.container_encoding == "xml" {
        let result = declared_versions(bytes, &mut metadata, budget);
        budget.keep(result);
    }
    metadata
}

fn declared_versions(bytes: &[u8], metadata: &mut WorkbenchMetadata, budget: &Budget) -> Parse<()> {
    let text = decode(bytes)?;
    let mut reader = Reader::new(&text);
    let mut current = String::new();
    let versions = &mut metadata.declared_versions;
    while let Some(event) = reader.next(budget)? {
        match event {
            Event::Start { name, attributes } => {
                if reader.depth() == 1 && metadata.root_element.is_none() {
                    metadata.root_element = Some(sanitize(&name));
                }
                for (key, value) in attributes {
                    if is_version(&key) && versions.len() < MAX_KEYS {
                        versions.insert(sanitize(&format!("{name}@{key}")), sanitize(&value));
                    }
                }
                current = name;
            }
            Event::Text(value) => {
                if is_version(&current) && versions.len() < MAX_KEYS {
                    versions.insert(sanitize(&current), sanitize(&value));
                }
            }
            Event::End { .. } => current.clear(),
        }
    }
    Ok(())
}

fn is_version(name: &str) -> bool {
    name.to_ascii_lowercase().contains("version")
}

fn release(metadata: &WorkbenchMetadata) -> Option<String> {
    metadata.declared_versions.get(RELEASE_KEY).cloned()
}

#[derive(Default)]
struct Companion {
    design_points: BTreeSet<String>,
    systems: BTreeSet<String>,
    candidates: BTreeMap<String, u64>,
    suffixes: BTreeMap<String, u64>,
    members: u64,
}

impl Companion {
    fn add(&mut self, relative: &str) {
        let parts: Vec<&str> = relative.split('/').collect();
        let skipped = |part: &&str| part.eq_ignore_ascii_case("_ProjectScratch");
        let (Some(file), false) = (parts.last(), parts.iter().any(skipped)) else {
            return;
        };
        let file = file.to_ascii_lowercase();
        if file.ends_with(".lock") {
            return;
        }
        self.members += 1;
        if let [point, system, _, ..] = parts[..] {
            let number = point.strip_prefix("dp").unwrap_or_default();
            if !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()) {
                self.design_points.insert(sanitize(point));
                if system != "global" {
                    self.systems.insert(sanitize(&format!("{point}/{system}")));
                }
            }
        }
        for id in name_candidates(&file) {
            *self.candidates.entry(id.to_string()).or_default() += 1;
        }
        if let Some((_, suffix)) = file.rsplit_once('.') {
            if self.suffixes.len() < MAX_KEYS || self.suffixes.contains_key(suffix) {
                *self.suffixes.entry(sanitize(suffix)).or_default() += 1;
            }
        }
    }

    fn describe(self, metadata: &mut WorkbenchMetadata, limit: usize) -> bool {
        let present = self.design_points.contains("dp0");
        metadata.companion_present = Some(present);
        metadata.design_points = self.design_points.into_iter().take(limit).collect();
        metadata.system_folders = self.systems.into_iter().take(limit).collect();
        metadata.member_candidates = self.candidates;
        metadata.member_suffixes = self.suffixes;
        metadata.member_count = self.members;
        present
    }
}

fn project(input: &Input, budget: &mut Budget) -> Parse<Verdict> {
    let mut metadata = read_project(input.bytes, budget);
    let stem = &input.path[..input.path.len() - ".wbpj".len()];
    let folder = format!("{stem}_files");
    let name = folder.rsplit('/').next().unwrap_or_default().to_string();
    let mut reference = Reference {
        role: "workbench_files",
        name: sanitize(&name),
        state: ReferenceState::Unchecked,
        path: None,
        reason: None,
    };
    let mut present = false;
    if let Some(files) = input.files {
        let mut companion = Companion::default();
        for (path, kind) in files.under(&format!("{folder}/")) {
            if kind == EntryKind::Link {
                let text = format!("companion link '{path}' was not followed");
                budget.warn(WarningCode::BlockedReference, text);
                continue;
            }
            companion.add(&path[folder.len() + 1..]);
        }
        present = companion.describe(&mut metadata, budget.limits.listed_items);
        reference.state = if present {
            reference.path = Some(folder);
            ReferenceState::Resolved
        } else {
            let text = format!("companion folder '{name}' has no dp0 design point");
            budget.warn(WarningCode::MissingReference, text);
            ReferenceState::Missing
        };
    }
    budget.warn(
        WarningCode::ProviderMissing,
        "parameters and links between systems need a Workbench reader",
    );
    let finding = Finding::new(PROJECT, metadata.clone())
        .version(release(&metadata))
        .status(Status::Partial)
        .references(vec![reference]);
    Ok(if present {
        Verdict::Confirmed(finding)
    } else {
        Verdict::Candidate(finding)
    })
}

fn packaged(archive: &Archive, budget: &mut Budget) -> Parse<Verdict> {
    let mut projects = archive.files().filter(|member| {
        !member.name.contains('/') && member.name.to_ascii_lowercase().ends_with(".wbpj")
    });
    let (Some(root), None) = (projects.next(), projects.next()) else {
        return Ok(Verdict::Rejected(
            "the archive does not hold exactly one root Workbench project",
        ));
    };
    let project_name = &root.name[..root.name.len() - ".wbpj".len()];
    let folder = format!("{project_name}_files/");
    let mut companion = Companion::default();
    let mut metadata = WorkbenchArchiveMetadata {
        archive_entries: archive.members.len() as u64,
        expanded_bytes: archive.expanded_size(),
        project_name: sanitize(project_name),
        ..WorkbenchArchiveMetadata::default()
    };
    for member in &archive.members {
        metadata.encrypted_entries += u64::from(member.encrypted);
        if member.compressed > 0 {
            let ratio = member.size as f64 / member.compressed as f64;
            metadata.largest_ratio = Some(metadata.largest_ratio.unwrap_or(0.0).max(ratio));
        }
        let Some(relative) = member.name.strip_prefix(&folder) else {
            continue;
        };
        if member.directory || member.blocked.is_some() {
            continue;
        }
        let lower = relative.to_ascii_lowercase();
        metadata.includes_results |= RESULT_SUFFIXES.iter().any(|s| lower.ends_with(s));
        metadata.includes_user_files |= lower.starts_with("user_files/");
        companion.add(relative);
    }
    if companion.members == 0 {
        return Ok(Verdict::Rejected(
            "the archive has no Workbench companion files",
        ));
    }
    let data = archive.read(root, budget);
    let mut status = Status::Partial;
    match budget.keep(data) {
        Some(data) => metadata.project = read_project(&data, budget),
        None => status = Status::Invalid,
    }
    companion.describe(&mut metadata.project, budget.limits.listed_items);
    budget.warn(
        WarningCode::ProviderMissing,
        "parameters and links between systems need a Workbench reader",
    );
    let reference = Reference::embedded("workbench_project", &root.name);
    let finding = Finding::new(ARCHIVE, metadata.clone())
        .version(release(&metadata.project))
        .status(status)
        .references(vec![reference]);
    Ok(Verdict::Confirmed(finding))
}
