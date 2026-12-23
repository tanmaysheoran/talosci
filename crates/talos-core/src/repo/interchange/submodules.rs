use super::*;

const MANIFEST: &str = ".talosmodules";
const MAX_DEPTH: usize = 64;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentPin {
    source: String,
    snapshot: Hash,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Components {
    version: u32,
    components: BTreeMap<String, ComponentPin>,
}

impl Components {
    fn read(bytes: Option<Vec<u8>>) -> Result<Self> {
        let manifest = match bytes {
            Some(bytes) => serde_json::from_slice(&bytes)?,
            None => Self {
                version: 1,
                components: BTreeMap::new(),
            },
        };
        if manifest.version != 1 {
            return Err(invalid("unsupported submodule manifest version"));
        }
        Ok(manifest)
    }

    fn validate(&self, entries: &BTreeMap<String, TreeEntry>) -> Result<()> {
        for (path, pin) in &self.components {
            portable_path(path)?;
            valid_source(&pin.source)?;
            if entries.keys().any(|file| overlaps(path, file))
                || self
                    .components
                    .keys()
                    .any(|other| path != other && overlaps(path, other))
            {
                return Err(invalid(format!(
                    "submodule mount overlaps another path: '{path}'"
                )));
            }
        }
        Ok(())
    }
}

fn overlaps(a: &str, b: &str) -> bool {
    a == b
        || a.strip_prefix(b)
            .is_some_and(|suffix| suffix.starts_with('/'))
        || b.strip_prefix(a)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

fn valid_source(source: &str) -> Result<()> {
    if source.is_empty()
        || !source
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(invalid(format!(
            "invalid component source alias '{source}'"
        )));
    }
    Ok(())
}

impl TalosRepo {
    pub fn pin_submodule(
        &self,
        path: &str,
        source: &str,
        repository: &Path,
        rev: &str,
    ) -> Result<Hash> {
        portable_path(path)?;
        valid_source(source)?;
        let component = Self::open(repository)?;
        if component.common_dir.canonicalize()? == self.common_dir.canonicalize()? {
            return Err(invalid(
                "submodule dependency cycle: repository references itself",
            ));
        }
        let snapshot = component.resolve_rev(rev)?;
        self.transition(|work| {
            self.require_idle()?;
            ensure_stage_lock(self, MANIFEST)?;
            let entries = self.staged_entries()?;
            let tracked = entries.get(MANIFEST);
            let mut manifest = Components::read(
                tracked
                    .map(|entry| self.read_artifact_bytes(&entry.artifact_id))
                    .transpose()?,
            )?;
            manifest.components.insert(
                path.to_owned(),
                ComponentPin {
                    source: source.into(),
                    snapshot,
                },
            );
            manifest.validate(&entries)?;
            let mut bytes = serde_json::to_vec_pretty(&manifest)?;
            bytes.push(b'\n');
            let artifact = self.ingest_locked_bytes(MANIFEST, &bytes)?;
            work.prepare_bytes(MANIFEST, &bytes, tracked.is_some(), false)?;
            work.apply()?;
            let entry = TreeEntry {
                path: MANIFEST.into(),
                artifact_id: artifact.artifact_id,
                mode: "0644".into(),
                hydration: Hydration::Eager,
            };
            self.stage_entry(MANIFEST, Some(&entry))?;
            self.refresh_stat(&entry, true)?;
            Ok(snapshot)
        })
    }

    pub fn list_submodules(&self, rev: &str) -> Result<BTreeMap<String, ComponentPin>> {
        let entries = self.entries(Some(self.resolve_rev(rev)?))?;
        let manifest = Components::read(
            entries
                .get(MANIFEST)
                .map(|entry| self.read_artifact_bytes(&entry.artifact_id))
                .transpose()?,
        )?;
        manifest.validate(&entries)?;
        Ok(manifest.components)
    }

    pub fn restore_submodules(
        &self,
        rev: &str,
        dest: &Path,
        sources: &BTreeMap<String, PathBuf>,
    ) -> Result<Vec<String>> {
        for source in sources.keys() {
            valid_source(source)?;
        }
        new_directory(dest, |root| {
            let snapshot = self.resolve_rev(rev)?;
            let mut restored = Vec::new();
            self.restore_component(snapshot, root, "", sources, &mut Vec::new(), &mut restored)?;
            Ok(restored)
        })
    }

    fn restore_component(
        &self,
        snapshot: Hash,
        directory: &Path,
        mount: &str,
        sources: &BTreeMap<String, PathBuf>,
        active: &mut Vec<PathBuf>,
        restored: &mut Vec<String>,
    ) -> Result<()> {
        let identity = self.common_dir.canonicalize()?;
        if active.contains(&identity) {
            return Err(invalid(format!("submodule dependency cycle at '{mount}'")));
        }
        if active.len() >= MAX_DEPTH {
            return Err(invalid("submodule dependency nesting limit exceeded"));
        }
        active.push(identity);
        let modules = self.list_submodules(&snapshot.to_hex())?;
        self.export_tree(&snapshot, directory)?;
        for (path, pin) in modules {
            let source = sources.get(&pin.source).ok_or_else(|| {
                invalid(format!("no local source configured for '{}'", pin.source))
            })?;
            let repo = Self::open(source)?;
            let child = directory.join(&path);
            let mount = if mount.is_empty() {
                path
            } else {
                format!("{mount}/{path}")
            };
            if child.try_exists()? {
                return Err(invalid(format!(
                    "submodule mount already exists at '{mount}'"
                )));
            }
            fs::create_dir_all(&child)?;
            repo.restore_component(pin.snapshot, &child, &mount, sources, active, restored)?;
            restored.push(mount);
        }
        active.pop();
        Ok(())
    }
}
