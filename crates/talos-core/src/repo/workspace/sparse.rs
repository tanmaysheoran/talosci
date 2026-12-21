use super::*;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

const FILE: &str = "SPARSE";

pub(in crate::repo) struct Sparse(GlobSet);

impl Sparse {
    fn compile(patterns: &[String]) -> Result<Self> {
        let mut set = GlobSetBuilder::new();
        for raw in patterns {
            let pattern = raw.trim_matches('/');
            if pattern.is_empty() || pattern.split('/').any(|p| p == ".." || ignore::reserved(p)) {
                return Err(TalosError::InvalidOperation(format!(
                    "invalid sparse pattern {raw}"
                )));
            }
            for value in [pattern.to_owned(), format!("{pattern}/**")] {
                let glob = GlobBuilder::new(&value)
                    .literal_separator(true)
                    .build()
                    .map_err(|e| TalosError::InvalidOperation(e.to_string()))?;
                set.add(glob);
            }
        }
        Ok(Self(set.build().map_err(|e| {
            TalosError::InvalidOperation(e.to_string())
        })?))
    }

    pub(in crate::repo) fn includes(&self, path: &str) -> bool {
        self.0.is_empty() || self.0.is_match(path)
    }
}

impl TalosRepo {
    pub(in crate::repo) fn sparse_rules(&self) -> Result<Sparse> {
        Sparse::compile(&self.sparse_patterns()?)
    }

    pub fn sparse_patterns(&self) -> Result<Vec<String>> {
        match fs::read(self.talos_dir.join(FILE)) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn set_sparse_patterns(&self, patterns: &[String]) -> Result<()> {
        let sparse = Sparse::compile(patterns)?;
        self.transition(|work| {
            self.require_idle()?;
            let status = self.require_clean()?;
            let state = self.talos_dir.join(FILE);
            if patterns.is_empty() {
                if state.try_exists()? {
                    fs::remove_file(state)?;
                }
            } else {
                atomic_write(&state, &serde_json::to_vec(patterns)?)?;
            }
            let lazy: HashSet<_> = status.lazy_unhydrated.iter().collect();
            self.replace_tree_selected(work, &self.entries(status.head_snapshot)?, false, |entry| {
                sparse.includes(&entry.path) && !lazy.contains(&entry.path)
            })
        })
    }
}
