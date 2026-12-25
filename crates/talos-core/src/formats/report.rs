use serde::Serialize;

use super::metadata::Metadata;
use super::references::Reference;
use crate::objects::ArtifactKind;

/// Schema label written to every inspection report.
pub const INSPECTION_SCHEMA: &str = "talos.inspection.v1";

const TEXT_CHARS: usize = 512;

/// How strongly the evidence supports the reported format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Unknown,
    Candidate,
    Ambiguous,
    Confirmed,
}

/// How much of the file the reader could account for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    Partial,
    Unavailable,
    Invalid,
}

/// Stable machine-readable warning categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WarningCode {
    Ambiguous,
    Contradicted,
    ProviderMissing,
    UnsupportedVersion,
    MissingReference,
    BlockedReference,
    UnsafePath,
    Encrypted,
    InertScript,
    Lazy,
    Limit,
    InvalidRecord,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Warning {
    pub code: WarningCode,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReaderInfo {
    pub id: &'static str,
    pub version: u32,
    pub provider: &'static str,
}

/// Units the source declares. An unknown unit stays `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Units {
    pub length: Option<String>,
}

/// An interactive view a later reader can offer. Built-in readers offer none yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct View {
    pub kind: String,
    pub id: String,
}

/// Read-only description of one file at one snapshot.
#[derive(Debug, Clone, Serialize)]
pub struct InspectionReport {
    pub schema: &'static str,
    pub snapshot: Option<String>,
    pub path: String,
    pub content_hash: Option<String>,
    pub size_bytes: u64,
    pub artifact_kind: Option<ArtifactKind>,
    pub format_id: Option<&'static str>,
    pub format_version: Option<String>,
    pub candidates: Vec<&'static str>,
    pub confidence: Confidence,
    pub status: Status,
    pub reader: Option<ReaderInfo>,
    pub units: Units,
    pub metadata: Metadata,
    pub references: Vec<Reference>,
    pub views: Vec<View>,
    pub warnings: Vec<Warning>,
}

/// Facts a reader established about one file.
#[derive(Debug, Clone)]
pub struct Finding {
    pub format_id: &'static str,
    pub format_version: Option<String>,
    pub status: Status,
    pub length_unit: Option<String>,
    pub metadata: Metadata,
    pub references: Vec<Reference>,
}

impl Finding {
    pub fn new(format_id: &'static str, metadata: impl Into<Metadata>) -> Self {
        Self {
            format_id,
            format_version: None,
            status: Status::Ok,
            length_unit: None,
            metadata: metadata.into(),
            references: Vec::new(),
        }
    }

    pub fn version(mut self, version: Option<String>) -> Self {
        self.format_version = version;
        self
    }

    pub fn status(mut self, status: Status) -> Self {
        self.status = status;
        self
    }

    pub fn length_unit(mut self, unit: Option<String>) -> Self {
        self.length_unit = unit;
        self
    }

    pub fn references(mut self, references: Vec<Reference>) -> Self {
        self.references = references;
        self
    }
}

/// Outcome of a bounded structural inspection.
#[derive(Debug, Clone)]
pub enum Verdict {
    /// Structure or a documented project role proves the format.
    Confirmed(Finding),
    /// The container is right but the evidence stops short of proof.
    Candidate(Finding),
    /// The bytes belong to something else.
    Rejected(&'static str),
}

/// Remove control characters and bound untrusted text before reporting it.
pub fn sanitize(text: &str) -> String {
    let mut clean = String::new();
    for (count, character) in text.trim().chars().enumerate() {
        if count == TEXT_CHARS {
            clean.push('…');
            break;
        }
        let hidden = character.is_control()
            || matches!(character, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        clean.push(if hidden { '\u{fffd}' } else { character });
    }
    clean
}
