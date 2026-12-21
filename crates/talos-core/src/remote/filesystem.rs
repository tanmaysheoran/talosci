use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use super::{valid_key, validate_ref, RemoteBackend};
use crate::cas::{atomic_write, Hash};
use crate::error::{Result, TalosError};
use crate::index::TagInfo;

/// Filesystem and shared mount backend using atomic directory creation for per-reference locks.
#[derive(Debug, Clone)]
pub struct LocalFsRemote {
    root: PathBuf,
}

impl LocalFsRemote {
    pub(crate) fn open(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn open_or_create(root: impl AsRef<Path>) -> Result<Self> {
        let remote = Self::open(root.as_ref().to_path_buf());
        ensure_safe(&remote.root, true)?;
        fs::create_dir_all(&remote.root)?;
        for dir in ["chunks", "objects", "layouts", "refs/heads"] {
            fs::create_dir_all(remote.directory(dir)?)?;
        }
        Ok(remote)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn checked_path(&self, key: &str, directory: bool) -> Result<PathBuf> {
        if !valid_key(key) {
            return Err(TalosError::InvalidOperation(format!(
                "invalid remote key '{key}'"
            )));
        }
        ensure_safe(&self.root, true)?;
        let mut path = self.root.clone();
        let mut parts = key.split('/').peekable();
        while let Some(part) = parts.next() {
            path.push(part);
            ensure_safe(&path, directory || parts.peek().is_some())?;
        }
        Ok(path)
    }

    fn directory(&self, key: &str) -> Result<PathBuf> {
        self.checked_path(key, true)
    }

    fn lock(&self, ref_name: &str) -> Result<RefLock> {
        let key = format!(".talos-sync/locks/{}", Hash::of_bytes(ref_name.as_bytes()));
        let path = self.directory(&key)?;
        let parent = path.parent().expect("lock directory parent");
        fs::create_dir_all(parent)?;
        match fs::create_dir(&path) {
            Ok(()) => Ok(RefLock(path)),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                Err(TalosError::InvalidOperation(format!(
                    "remote ref '{ref_name}' is locked by another writer; retry after it finishes"
                )))
            }
            Err(err) => Err(err.into()),
        }
    }

    fn publish_ref(&self, name: &str, lock: &RefLock, data: &[u8]) -> Result<()> {
        let path = self.checked_path(name, false)?;
        let parent = path.parent().expect("remote ref parent");
        fs::create_dir_all(parent)?;
        let mut temp = NamedTempFile::new_in(&lock.0)?;
        temp.write_all(data)?;
        temp.as_file().sync_all()?;
        temp.persist(&path).map_err(|err| err.error)?;
        sync_directory(parent)
    }

    pub(crate) fn get_tag(&self, name: &str) -> Result<Option<TagInfo>> {
        let reference = format!("refs/tags/{name}");
        validate_ref(&reference)?;
        let data = match fs::read_to_string(self.checked_path(&reference, false)?) {
            Ok(data) => data,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        if let Ok(target) = Hash::from_hex(data.trim()) {
            return Ok(Some(TagInfo {
                name: name.into(),
                target,
                annotation: None,
            }));
        }
        let tag: TagInfo = serde_json::from_str(&data)?;
        if tag.name != name {
            return Err(TalosError::InvalidOperation(format!(
                "remote tag '{name}' has a mismatched name"
            )));
        }
        Ok(Some(tag))
    }

    pub(crate) fn put_tag(&self, tag: &TagInfo) -> Result<()> {
        let name = format!("refs/tags/{}", tag.name);
        validate_ref(&name)?;
        let lock = self.lock(&name)?;
        if let Some(old) = self.get_tag(&tag.name)? {
            return if old == *tag {
                Ok(())
            } else {
                Err(TalosError::RefAlreadyExists(name))
            };
        }
        let data = if tag.annotation.is_some() {
            serde_json::to_vec(tag)?
        } else {
            format!("{}\n", tag.target.to_hex()).into_bytes()
        };
        self.publish_ref(&name, &lock, &data)
    }

    fn preserve_displaced(
        &self,
        name: &str,
        expected: &Hash,
        target: &Hash,
        actor: &str,
    ) -> Result<()> {
        let record = serde_json::to_vec(&serde_json::json!({
            "ref": name, "previous": expected, "target": target, "actor": actor,
            "reason": "force-with-lease", "timestamp": chrono::Utc::now().to_rfc3339()
        }))?;
        let key = format!(".talos-sync/recovery/{}", Hash::of_bytes(&record));
        let path = self.checked_path(&key, false)?;
        atomic_write(&path, &record)?;
        sync_directory(path.parent().expect("recovery directory"))
    }
}

fn ensure_safe(path: &Path, directory: bool) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if (directory && meta.is_dir()) || (!directory && meta.is_file()) => Ok(()),
        Ok(_) => Err(TalosError::InvalidOperation(format!(
            "unsafe remote path '{}'",
            path.display()
        ))),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> Result<()> {
    Ok(fs::File::open(path)?.sync_all()?)
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path) -> Result<()> {
    Ok(())
}

struct RefLock(PathBuf);

impl Drop for RefLock {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

impl RemoteBackend for LocalFsRemote {
    fn get_tag(&self, name: &str) -> Result<Option<TagInfo>> {
        self.get_tag(name)
    }

    fn put_tag(&self, tag: &TagInfo) -> Result<()> {
        self.put_tag(tag)
    }

    fn exists(&self, key: &str) -> Result<bool> {
        let path = self.checked_path(key, false)?;
        Ok(path.try_exists()?)
    }

    fn get(&self, key: &str) -> Result<Vec<u8>> {
        let path = self.checked_path(key, false)?;
        match fs::read(path) {
            Ok(data) => Ok(data),
            Err(err) if err.kind() == ErrorKind::NotFound => {
                Err(TalosError::ObjectNotFound(format!("remote key '{key}'")))
            }
            Err(err) => Err(err.into()),
        }
    }

    fn put(&self, key: &str, data: &[u8]) -> Result<()> {
        if key.starts_with("refs/") || key.starts_with(".talos-sync/") {
            return Err(TalosError::InvalidOperation("reserved remote key".into()));
        }
        let path = self.checked_path(key, false)?;
        if !path.try_exists()? {
            atomic_write(&path, data)?;
        }
        Ok(())
    }

    fn list_refs(&self) -> Result<BTreeMap<String, Hash>> {
        let mut refs = BTreeMap::new();
        for prefix in ["refs/heads", "refs/tags"] {
            let dir = self.directory(prefix)?;
            if dir.try_exists()? {
                self.collect_refs(&dir, prefix, &mut refs)?;
            }
        }
        Ok(refs)
    }

    fn get_ref(&self, name: &str) -> Result<Option<Hash>> {
        if let Some(tag) = name.strip_prefix("refs/tags/") {
            return Ok(self.get_tag(tag)?.map(|tag| tag.target));
        }
        validate_ref(name)?;
        match fs::read_to_string(self.checked_path(name, false)?) {
            Ok(data) => Ok(Some(Hash::from_hex(data.trim())?)),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    fn supports_conditional_refs(&self) -> bool {
        true
    }

    fn compare_and_swap_ref(
        &self,
        name: &str,
        expected: Option<&Hash>,
        target: &Hash,
        replacement_actor: Option<&str>,
    ) -> Result<()> {
        validate_ref(name)?;
        if !name.starts_with("refs/heads/") {
            return Err(TalosError::InvalidOperation(
                "branch reference required".into(),
            ));
        }
        let lock = self.lock(name)?;
        if self.get_ref(name)?.as_ref() != expected {
            return Err(TalosError::InvalidOperation(format!(
                "remote ref '{name}' changed during push"
            )));
        }
        if expected == Some(target) {
            return Ok(());
        }
        if let (Some(old), Some(actor)) = (expected, replacement_actor) {
            self.preserve_displaced(name, old, target, actor)?;
        }
        self.publish_ref(name, &lock, format!("{}\n", target.to_hex()).as_bytes())
    }
}

impl LocalFsRemote {
    fn collect_refs(
        &self,
        dir: &Path,
        prefix: &str,
        refs: &mut BTreeMap<String, Hash>,
    ) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| TalosError::InvalidOperation("remote ref name is not UTF-8".into()))?;
            let key = format!("{prefix}/{name}");
            if entry.file_type()?.is_dir() {
                self.collect_refs(&self.directory(&key)?, &key, refs)?;
            } else if let Some(target) = self.get_ref(&key)? {
                refs.insert(key, target);
            }
        }
        Ok(())
    }
}
