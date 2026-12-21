use super::*;

impl TalosRepo {
    pub fn normalize_rel_path(&self, raw: &str) -> Result<String> {
        let p = Path::new(raw);
        let rel = if p.is_absolute() {
            p.strip_prefix(&self.root).map_err(|_| {
                TalosError::InvalidOperation(format!(
                    "path '{}' is outside repository root",
                    p.display()
                ))
            })?
        } else {
            p
        };

        let mut parts: Vec<String> = Vec::new();
        for comp in rel.components() {
            match comp {
                Component::CurDir => {}
                Component::Normal(os) => parts.push(os.to_string_lossy().to_string()),
                Component::ParentDir => {
                    if parts.pop().is_none() {
                        return Err(TalosError::InvalidOperation(format!(
                            "path '{raw}' escapes repository root"
                        )));
                    }
                }
                Component::RootDir | Component::Prefix(_) => {
                    return Err(TalosError::InvalidOperation(format!(
                        "invalid relative path '{raw}'"
                    )));
                }
            }
        }
        if parts.is_empty() {
            return Err(TalosError::InvalidOperation("empty path".into()));
        }
        Ok(parts.join("/"))
    }

    pub(in crate::repo) fn abs_path(&self, rel_posix: &str) -> PathBuf {
        let mut p = self.root.clone();
        for seg in rel_posix.split('/') {
            p.push(seg);
        }
        p
    }

    pub(in crate::repo) fn walk_workspace(&self, ignore: &IgnoreMatcher) -> Result<Vec<String>> {
        let mut files = Vec::new();
        for entry in walkdir::WalkDir::new(&self.root)
            .into_iter()
            .filter_entry(|e| {
                if e.depth() == 0 {
                    return true;
                }
                let name = e.file_name().to_string_lossy();
                if name == ".talos" || name == ".git" {
                    return false;
                }
                if let Ok(rel) = e.path().strip_prefix(&self.root) {
                    let posix = rel.to_string_lossy().replace('\\', "/");
                    return !ignore.is_ignored(&posix);
                }
                true
            })
        {
            let entry = entry.map_err(|e| std::io::Error::other(e.to_string()))?;
            if entry.file_type().is_file() {
                if let Ok(rel) = entry.path().strip_prefix(&self.root) {
                    let posix = rel.to_string_lossy().replace('\\', "/");
                    if !ignore.is_ignored(&posix) {
                        files.push(posix);
                    }
                }
            }
        }
        files.sort();
        Ok(files)
    }
}
