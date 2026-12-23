use super::*;

pub(in crate::repo) const REGULAR: &str = "0644";
pub(in crate::repo) const EXECUTABLE: &str = "0755";
pub(in crate::repo) const LINK: &str = "120000";

pub(in crate::repo) fn mode(meta: &fs::Metadata) -> Result<&'static str> {
    if meta.is_symlink() {
        return Ok(LINK);
    }
    if !meta.is_file() {
        return Err(TalosError::InvalidOperation(
            "unsupported workspace file type".into(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 != 0 {
            return Ok(EXECUTABLE);
        }
    }
    Ok(REGULAR)
}

pub(in crate::repo) fn present(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(false)
        }
        Err(e) => Err(e.into()),
    }
}

pub(in crate::repo) fn link_bytes(path: &Path) -> Result<Vec<u8>> {
    fs::read_link(path)?
        .to_str()
        .map(|s| s.as_bytes().to_vec())
        .ok_or_else(|| {
            TalosError::InvalidOperation(format!("non-UTF-8 symbolic link at {}", path.display()))
        })
}

pub(in crate::repo) fn content_hash(path: &Path, mode: &str) -> Result<Hash> {
    if mode == LINK {
        Ok(Hash::of_bytes(&link_bytes(path)?))
    } else {
        hash_file(path)
    }
}

pub(in crate::repo) fn fingerprint(hash: Hash, mode: &str) -> Hash {
    match mode {
        LINK => Hash::derive_key("talosci workspace symbolic link v1", hash.as_bytes()),
        EXECUTABLE => Hash::derive_key("talosci workspace executable v1", hash.as_bytes()),
        _ => hash,
    }
}

pub(super) fn same_node(a: &Path, b: &Path) -> Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let a = fs::symlink_metadata(a)?;
        let b = fs::symlink_metadata(b)?;
        Ok(a.dev() == b.dev() && a.ino() == b.ino())
    }
    #[cfg(not(unix))]
    {
        Ok(same_file::is_same_file(a, b)?)
    }
}

impl TalosRepo {
    pub(in crate::repo) fn validate_link(&self, rel: &str, bytes: &[u8]) -> Result<()> {
        let unsafe_target =
            || TalosError::InvalidOperation(format!("unsafe symbolic link target at {rel}"));
        let value = std::str::from_utf8(bytes).map_err(|_| unsafe_target())?;
        if value.is_empty() || value.contains(['\\', '\0', ':']) {
            return Err(unsafe_target());
        }
        let start = Path::new(rel).parent().unwrap();
        let mut stack = start.to_path_buf();
        for component in Path::new(value).components() {
            match component {
                Component::CurDir => (),
                Component::ParentDir if stack.pop() => (),
                Component::Normal(name) if !ignore::reserved(&name.to_string_lossy()) => {
                    stack.push(name);
                    let target = self.root.join(&stack);
                    match fs::symlink_metadata(target) {
                        Ok(meta) if meta.is_symlink() => return Err(unsafe_target()),
                        Err(e)
                            if !matches!(
                                e.kind(),
                                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                            ) =>
                        {
                            return Err(e.into());
                        }
                        _ => (),
                    }
                }
                _ => return Err(unsafe_target()),
            }
        }
        Ok(())
    }
}

pub(super) fn set_executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    }
    #[cfg(not(unix))]
    return Err(TalosError::InvalidOperation(
        "executable mode is unsupported on this platform".into(),
    ));
    Ok(())
}

pub(super) fn create_link(path: &Path, target: &[u8]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        std::os::unix::fs::symlink(std::ffi::OsStr::from_bytes(target), path)?;
        Ok(())
    }
    #[cfg(not(unix))]
    Err(TalosError::InvalidOperation(
        "symbolic links are unsupported on this platform".into(),
    ))
}
