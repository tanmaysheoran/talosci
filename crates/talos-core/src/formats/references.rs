use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Serialize;

use super::report::sanitize;

const MAX_REFERENCE_BYTES: usize = 4_096;

/// Whether a recorded reference leads to a file in the same snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceState {
    Resolved,
    Missing,
    Blocked,
    Embedded,
    Unchecked,
}

/// A dependency recorded inside a file. Nothing outside the snapshot is ever opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reference {
    pub role: &'static str,
    /// Relative spelling from the source, or only the file name when blocked.
    pub name: String,
    pub state: ReferenceState,
    pub path: Option<String>,
    pub reason: Option<&'static str>,
}

impl Reference {
    pub fn embedded(role: &'static str, member: &str) -> Self {
        Self {
            role,
            name: sanitize(member),
            state: ReferenceState::Embedded,
            path: None,
            reason: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Link,
}

/// Paths tracked by the inspected snapshot.
#[derive(Debug, Default)]
pub struct SnapshotFiles {
    entries: Vec<(String, EntryKind)>,
    folded: OnceLock<HashMap<String, usize>>,
}

impl SnapshotFiles {
    pub fn new(entries: impl IntoIterator<Item = (String, EntryKind)>) -> Self {
        let mut entries: Vec<_> = entries.into_iter().collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        Self {
            entries,
            folded: OnceLock::new(),
        }
    }

    pub fn get(&self, path: &str) -> Option<EntryKind> {
        self.entries
            .binary_search_by(|entry| entry.0.as_str().cmp(path))
            .ok()
            .map(|index| self.entries[index].1)
    }

    /// Entries whose path starts with `prefix`, in path order.
    pub fn under<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = (&'a str, EntryKind)> {
        let start = self
            .entries
            .partition_point(|entry| entry.0.as_str() < prefix);
        self.entries[start..]
            .iter()
            .take_while(move |entry| entry.0.starts_with(prefix))
            .map(|entry| (entry.0.as_str(), entry.1))
    }

    fn has_case_variant(&self, path: &str) -> bool {
        self.folded
            .get_or_init(|| {
                let names = self.entries.iter().enumerate();
                names.map(|(at, e)| (e.0.to_lowercase(), at)).collect()
            })
            .contains_key(&path.to_lowercase())
    }
}

/// Resolve a recorded path relative to the file that contains it.
pub fn resolve(
    owner: &str,
    raw: &str,
    role: &'static str,
    files: Option<&SnapshotFiles>,
) -> Reference {
    let relative = match relative_path(owner, raw) {
        Ok(path) => path,
        Err(reason) => {
            return Reference {
                role,
                name: base_name(raw),
                state: ReferenceState::Blocked,
                path: None,
                reason: Some(reason),
            }
        }
    };
    let (state, path, reason) = match files {
        None => (ReferenceState::Unchecked, None, None),
        Some(files) => match files.get(&relative) {
            Some(EntryKind::File) => (ReferenceState::Resolved, Some(relative), None),
            Some(EntryKind::Link) => (ReferenceState::Blocked, None, Some("symbolic_link")),
            None if files.has_case_variant(&relative) => {
                (ReferenceState::Missing, None, Some("case_mismatch"))
            }
            None => (ReferenceState::Missing, None, None),
        },
    };
    Reference {
        role,
        name: sanitize(raw),
        state,
        path,
        reason,
    }
}

fn base_name(raw: &str) -> String {
    let path = raw.split(['?', '#']).next().unwrap_or_default();
    let path = path.trim_end_matches(['/', '\\']);
    sanitize(path.rsplit(['/', '\\', ':']).next().unwrap_or_default())
}

fn relative_path(owner: &str, raw: &str) -> Result<String, &'static str> {
    if raw.len() > MAX_REFERENCE_BYTES {
        return Err("too_long");
    }
    if raw.chars().any(char::is_control) {
        return Err("control_characters");
    }
    let bytes = raw.as_bytes();
    if raw.contains("://") || raw.to_ascii_lowercase().starts_with("file:") {
        return Err("remote");
    }
    if raw.starts_with(['/', '\\']) || (bytes.len() > 1 && bytes[1] == b':') {
        return Err("absolute");
    }
    if raw.starts_with('~') || raw.contains(['$', '%']) {
        return Err("variable");
    }
    if raw.contains(':') {
        return Err("remote");
    }
    let mut parts: Vec<&str> = owner.split('/').collect();
    parts.pop();
    for part in raw.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or("escapes_snapshot")?;
            }
            name => parts.push(name),
        }
    }
    if parts.is_empty() {
        return Err("escapes_snapshot");
    }
    Ok(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> SnapshotFiles {
        SnapshotFiles::new([
            ("cad/lib/bolt.ma".into(), EntryKind::File),
            ("cad/link.ma".into(), EntryKind::Link),
            ("other/bolt.ma".into(), EntryKind::File),
        ])
    }

    #[test]
    fn only_exact_snapshot_files_resolve() {
        let files = files();
        let check = |raw: &str| {
            let found = resolve("cad/scene.ma", raw, "scene", Some(&files));
            (found.state, found.path, found.reason)
        };
        let resolved = |path: &str| (ReferenceState::Resolved, Some(path.to_string()), None);
        let blocked = |reason| (ReferenceState::Blocked, None, Some(reason));
        assert_eq!(check("lib/bolt.ma"), resolved("cad/lib/bolt.ma"));
        assert_eq!(check(".\\lib\\.\\bolt.ma"), resolved("cad/lib/bolt.ma"));
        assert_eq!(check("../other/bolt.ma"), resolved("other/bolt.ma"));
        assert_eq!(check("bolt.ma"), (ReferenceState::Missing, None, None));
        assert_eq!(
            check("lib/Bolt.ma"),
            (ReferenceState::Missing, None, Some("case_mismatch"))
        );
        assert_eq!(check("link.ma"), blocked("symbolic_link"));
        assert_eq!(check("../../etc/passwd"), blocked("escapes_snapshot"));
        assert_eq!(check("/etc/passwd"), blocked("absolute"));
        assert_eq!(check("\\\\host\\share\\a.ma"), blocked("absolute"));
        assert_eq!(check("C:/work/a.ma"), blocked("absolute"));
        assert_eq!(check("https://host/a.ma"), blocked("remote"));
        assert_eq!(check("$HOME/a.ma"), blocked("variable"));
        assert_eq!(check("a\0.ma"), blocked("control_characters"));
        assert_eq!(check(&"a".repeat(5_000)), blocked("too_long"));
    }

    #[test]
    fn blocked_references_hide_host_directories() {
        for raw in ["C:\\Users\\sam\\bolt.ma", "/home/sam/bolt.ma"] {
            assert_eq!(resolve("a.ma", raw, "scene", None).name, "bolt.ma");
        }
    }
}
