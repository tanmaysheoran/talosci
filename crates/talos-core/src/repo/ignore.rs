//! `.talosignore` matcher (git-style globs; always ignores `.talos/` and `.git/` by default).

use std::fs;
use std::path::Path;

use globset::{Glob, GlobSet, GlobSetBuilder};

use crate::error::Result;

pub const DEFAULT_TALOSIGNORE: &str = "\
# TalosCI ignore patterns (Git-style globs)
.talos/
.git/
__pycache__/
*.pyc
.DS_Store
";

pub struct IgnoreMatcher {
    set: GlobSet,
}

impl IgnoreMatcher {
    pub fn load(repo_root: &Path) -> Result<Self> {
        let mut builder = GlobSetBuilder::new();
        // Built-in mandatory ignores so Talos coexists seamlessly with Git repos.
        for builtin in [".talos", ".talos/**", ".git", ".git/**"] {
            if let Ok(g) = Glob::new(builtin) {
                builder.add(g);
            }
        }

        let ignore_path = repo_root.join(".talosignore");
        if ignore_path.exists() {
            let content = fs::read_to_string(&ignore_path)?;
            for raw_line in content.lines() {
                let line = raw_line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let trimmed = line.trim_end_matches('/');
                if line.ends_with('/') {
                    if let Ok(g) = Glob::new(trimmed) {
                        builder.add(g);
                    }
                    if let Ok(g) = Glob::new(&format!("{trimmed}/**")) {
                        builder.add(g);
                    }
                    if !trimmed.contains('/') {
                        if let Ok(g) = Glob::new(&format!("**/{trimmed}/**")) {
                            builder.add(g);
                        }
                    }
                } else {
                    if let Ok(g) = Glob::new(line) {
                        builder.add(g);
                    }
                    if !line.contains('/') {
                        if let Ok(g) = Glob::new(&format!("**/{line}")) {
                            builder.add(g);
                        }
                    }
                }
            }
        }

        let set = builder
            .build()
            .map_err(|e| std::io::Error::other(format!("invalid .talosignore glob: {e}")))?;
        Ok(Self { set })
    }

    pub fn is_ignored(&self, rel_posix_path: &str) -> bool {
        let normalized = rel_posix_path.trim_start_matches("./");
        if normalized.is_empty() {
            return false;
        }
        self.set.is_match(normalized)
    }
}
