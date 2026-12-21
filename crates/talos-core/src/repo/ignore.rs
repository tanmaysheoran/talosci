//! Ordered, scoped `.talosignore` rules.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use globset::{GlobBuilder, GlobMatcher};

use crate::error::Result;

pub const DEFAULT_TALOSIGNORE: &str = "\
# TalosCI ignore patterns (Git-style globs)
.talos/
.git/
__pycache__/
*.pyc
.DS_Store
";

struct Rule {
    matcher: GlobMatcher,
    basename: bool,
    directory: bool,
    ignored: bool,
}

pub struct IgnoreMatcher {
    rules: BTreeMap<String, Vec<Rule>>,
}

pub(in crate::repo) fn reserved(name: &str) -> bool {
    name.eq_ignore_ascii_case(".talos") || name.eq_ignore_ascii_case(".git")
}

impl IgnoreMatcher {
    pub fn load(repo_root: &Path) -> Result<Self> {
        let mut rules = BTreeMap::new();
        let entries = walkdir::WalkDir::new(repo_root)
            .into_iter()
            .filter_entry(|entry| !reserved(&entry.file_name().to_string_lossy()));
        for entry in entries {
            let entry = entry.map_err(std::io::Error::other)?;
            if entry.file_name() == ".talosignore" && entry.file_type().is_file() {
                let scope = entry
                    .path()
                    .parent()
                    .unwrap()
                    .strip_prefix(repo_root)
                    .unwrap();
                let content = fs::read_to_string(entry.path())?;
                rules.insert(
                    scope.to_string_lossy().replace('\\', "/"),
                    content.lines().filter_map(Rule::parse).collect(),
                );
            }
        }
        Ok(Self { rules })
    }

    pub fn is_ignored(&self, rel_posix_path: &str) -> bool {
        let path = rel_posix_path.trim_start_matches("./");
        if path.split('/').any(reserved) {
            return true;
        }
        let mut ignored = false;
        for end in std::iter::once(0).chain(path.match_indices('/').map(|(i, _)| i)) {
            let scope = &path[..end];
            let local = path[end..].trim_start_matches('/');
            for rule in self.rules.get(scope).into_iter().flatten() {
                if rule.matches(local) {
                    ignored = rule.ignored;
                }
            }
        }
        ignored
    }
}

impl Rule {
    fn parse(line: &str) -> Option<Self> {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let (pattern, ignored) = line.strip_prefix('!').map_or((line, true), |p| (p, false));
        let directory = pattern.ends_with('/');
        let pattern = pattern.trim_end_matches('/');
        let basename = !pattern.contains('/');
        let matcher = GlobBuilder::new(pattern.trim_start_matches('/'))
            .literal_separator(true)
            .build()
            .ok()?
            .compile_matcher();
        Some(Self {
            matcher,
            basename,
            directory,
            ignored,
        })
    }

    fn matches(&self, local: &str) -> bool {
        let dirs = local.match_indices('/').map(|(index, _)| &local[..index]);
        dirs.chain((!self.directory).then_some(local)).any(|path| {
            let target = if self.basename {
                path.rsplit('/').next().unwrap()
            } else {
                path
            };
            self.matcher.is_match(target)
        })
    }
}
