use super::input::{Budget, Limits, Parse, Stop};
use super::metadata::Metadata;
use super::probe::{suffix_length, ProbeInput, Signal};
use super::references::{resolve, Reference, ReferenceState, SnapshotFiles};
use super::report::{
    Confidence, Finding, InspectionReport, ReaderInfo, Status, Units, Verdict, WarningCode,
    INSPECTION_SCHEMA,
};
use super::{ansys, cad, cfd, native};

/// A format the registry can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatDescriptor {
    /// Stable `family/slug` identifier, independent of `ArtifactKind`.
    pub id: &'static str,
    pub label: &'static str,
    /// Case-insensitive name endings. A trailing `#` stands for digits.
    pub suffixes: &'static [&'static str],
}

pub(super) struct FormatReader {
    pub version: u32,
    pub formats: &'static [FormatDescriptor],
    pub probe: fn(&ProbeInput) -> Signal,
    pub inspect: fn(&Input, &mut Budget) -> Parse<Verdict>,
}

static READERS: &[&FormatReader] = &[
    &cad::step::READER,
    &cad::stl::READER,
    &cfd::gmsh::READER,
    &native::blender::READER,
    &native::maya_ascii::READER,
    &native::maya_binary::READER,
    &native::fusion::READER,
    &native::freecad::READER,
    &native::solidworks::READER,
    &ansys::workbench::READER,
    &ansys::fluent::READER,
    &ansys::fluent_hdf5::READER,
];

/// Every format known to the registry.
pub fn formats() -> impl Iterator<Item = &'static FormatDescriptor> {
    READERS.iter().flat_map(|reader| reader.formats)
}

/// Format IDs a file name suggests, sorted. The longest matching ending wins.
pub fn name_candidates(path: &str) -> Vec<&'static str> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let matches: Vec<_> = formats()
        .filter_map(|format| {
            let lengths = format.suffixes.iter();
            let longest = lengths.filter_map(|suffix| suffix_length(name, suffix));
            longest.max().map(|length| (length, format.id))
        })
        .collect();
    let best = matches.iter().map(|(length, _)| *length).max();
    let mut ids: Vec<_> = matches
        .into_iter()
        .filter(|(length, _)| Some(*length) == best)
        .map(|(_, id)| id)
        .collect();
    ids.sort_unstable();
    ids
}

/// A complete file and the snapshot paths its references may resolve to.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub path: &'a str,
    pub bytes: &'a [u8],
    pub files: Option<&'a SnapshotFiles>,
}

pub(super) struct Input<'a> {
    pub path: &'a str,
    pub bytes: &'a [u8],
    pub files: Option<&'a SnapshotFiles>,
    pub hints: Vec<&'static str>,
}

impl Input<'_> {
    pub fn hinted(&self, id: &str) -> bool {
        self.hints.contains(&id)
    }

    pub fn resolve(&self, raw: &str, role: &'static str) -> Reference {
        resolve(self.path, raw, role, self.files)
    }

    /// Resolve recorded paths once each and warn about the ones that lead nowhere.
    pub fn resolve_all(
        &self,
        recorded: impl IntoIterator<Item = (&'static str, String)>,
        budget: &mut Budget,
    ) -> Vec<Reference> {
        let mut found: Vec<Reference> = Vec::new();
        for (role, raw) in recorded {
            let reference = self.resolve(&raw, role);
            if reference.name.is_empty() || found.contains(&reference) {
                continue;
            }
            if found.len() == budget.limits.references {
                budget.warn(WarningCode::Limit, "more references than the limit allows");
                break;
            }
            let code = match reference.state {
                ReferenceState::Missing => Some(WarningCode::MissingReference),
                ReferenceState::Blocked => Some(WarningCode::BlockedReference),
                _ => None,
            };
            if let Some(code) = code {
                budget.warn(code, format!("{role} '{}'", reference.name));
            }
            found.push(reference);
        }
        found
    }
}

/// Describe a file from its name alone, for content that cannot be read.
pub fn inspect_name(path: &str, size: u64, code: WarningCode, message: &str) -> InspectionReport {
    let limits = Limits::default();
    let mut budget = Budget::new(&limits);
    budget.warn(code, message);
    undecided(path, size, name_candidates(path), budget)
}

/// Identify a complete file and extract the metadata its reader can verify.
pub fn inspect_bytes(source: Source, limits: &Limits) -> InspectionReport {
    let size = source.bytes.len() as u64;
    let mut budget = Budget::new(limits);
    if size > limits.input_bytes {
        budget.warn(WarningCode::Limit, "the file exceeds the inspection limit");
        return undecided(source.path, size, name_candidates(source.path), budget);
    }
    let mut hints = name_candidates(source.path);
    let input = Input {
        path: source.path,
        bytes: source.bytes,
        files: source.files,
        hints: hints.clone(),
    };
    let mut confirmed = Vec::new();
    let mut possible = Vec::new();
    let mut contradictions = Vec::new();
    for reader in READERS {
        let owned = |id: &&str| reader.formats.iter().any(|format| format.id == *id);
        let hinted = hints.iter().any(owned);
        let signal = (reader.probe)(&ProbeInput {
            name: source.path.rsplit('/').next().unwrap_or(source.path),
            size,
            head: &source.bytes[..source.bytes.len().min(limits.probe_bytes)],
            hinted,
        });
        let verdict = match signal {
            Signal::Absent => continue,
            Signal::Mismatch(reason) => Ok(Verdict::Rejected(reason)),
            Signal::Plausible => (reader.inspect)(&input, &mut budget),
        };
        match verdict {
            Ok(Verdict::Confirmed(finding)) => confirmed.push((*reader, finding)),
            Ok(Verdict::Candidate(finding)) => possible.push((*reader, finding)),
            Ok(Verdict::Rejected(reason)) if hinted => {
                hints.retain(|id| !owned(id));
                contradictions.push(reason);
            }
            Ok(Verdict::Rejected(_)) => {}
            Err(stop) if hinted || matches!(stop, Stop::Limit(_)) => budget.note(stop),
            Err(_) => {}
        }
    }
    let name_agrees = confirmed
        .iter()
        .chain(&possible)
        .any(|(_, finding): &(&FormatReader, Finding)| input.hinted(finding.format_id));
    if !name_agrees {
        for reason in contradictions {
            budget.warn(WarningCode::Contradicted, reason);
        }
    }
    let confidence = match (confirmed.len(), possible.len()) {
        (1, _) => Confidence::Confirmed,
        (0, 1) => Confidence::Candidate,
        (0, 0) => return undecided(source.path, size, hints, budget),
        _ => Confidence::Ambiguous,
    };
    let mut found = if confirmed.is_empty() {
        possible
    } else {
        confirmed
    };
    if confidence == Confidence::Ambiguous {
        let mut ids: Vec<_> = found.iter().map(|(_, finding)| finding.format_id).collect();
        ids.sort_unstable();
        return undecided(source.path, size, ids, budget);
    }
    let (reader, finding) = found.remove(0);
    let ids = vec![finding.format_id];
    let mut report = undecided(source.path, size, ids, budget);
    describe(&mut report, reader, finding);
    report.confidence = confidence;
    report
}

fn describe(report: &mut InspectionReport, reader: &FormatReader, finding: Finding) {
    report.format_id = Some(finding.format_id);
    report.format_version = finding.format_version;
    report.status = finding.status;
    report.reader = Some(ReaderInfo {
        id: finding.format_id,
        version: reader.version,
        provider: "builtin",
    });
    report.units = Units {
        length: finding.length_unit,
    };
    report.metadata = finding.metadata;
    report.references = finding.references;
}

fn undecided(
    path: &str,
    size: u64,
    candidates: Vec<&'static str>,
    mut budget: Budget,
) -> InspectionReport {
    let confidence = match candidates.len() {
        0 => Confidence::Unknown,
        1 => Confidence::Candidate,
        _ => {
            budget.warn(WarningCode::Ambiguous, "several formats fit this file");
            Confidence::Ambiguous
        }
    };
    InspectionReport {
        schema: INSPECTION_SCHEMA,
        snapshot: None,
        path: path.to_string(),
        content_hash: None,
        size_bytes: size,
        artifact_kind: None,
        format_id: None,
        format_version: None,
        candidates,
        confidence,
        status: Status::Unavailable,
        reader: None,
        units: Units::default(),
        metadata: Metadata::default(),
        references: Vec::new(),
        views: Vec::new(),
        warnings: budget.warnings,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn descriptors_are_unique_and_declare_lowercase_suffixes() {
        let mut ids = BTreeSet::new();
        for format in formats() {
            assert!(ids.insert(format.id), "{}", format.id);
            assert_eq!(format.id.split('/').count(), 2, "{}", format.id);
            assert!(!format.label.is_empty() && !format.suffixes.is_empty());
            for suffix in format.suffixes {
                assert!(suffix.starts_with('.'), "{suffix}");
                assert_eq!(*suffix, suffix.to_ascii_lowercase());
            }
        }
    }

    #[test]
    fn shared_names_stay_ambiguous_in_sorted_order() {
        let shared = ["ansys/fluent-mesh", "cfd/gmsh-mesh"];
        assert_eq!(name_candidates("grid.MSH"), shared);
        assert_eq!(name_candidates("grid.msh.h5"), ["ansys/fluent-mesh-hdf5"]);
        assert!(name_candidates("results.h5").is_empty());
        assert!(name_candidates("car.blend/notes").is_empty());
        let report = inspect_name("grid.msh", 9, WarningCode::Lazy, "not downloaded");
        assert_eq!(report.confidence, Confidence::Ambiguous);
        assert_eq!(report.status, Status::Unavailable);
        assert_eq!(report.format_id, None);
    }
}
