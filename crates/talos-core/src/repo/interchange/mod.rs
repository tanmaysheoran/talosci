use super::*;
use std::io::Write;
use std::process::{Command, Stdio};

mod bundle;
mod extensions;
mod git;
mod patch;
mod shallow;
mod signing;
mod submodules;

pub use git::GitReport;
pub(crate) use shallow::Promises;
pub use signing::SignatureRecord;
pub use submodules::ComponentPin;

fn invalid(message: impl Into<String>) -> TalosError {
    TalosError::InvalidOperation(message.into())
}

fn captured(command: &mut Command, input: &[u8]) -> Result<std::process::Output> {
    let mut stdin = tempfile::tempfile()?;
    stdin.write_all(input)?;
    std::io::Seek::rewind(&mut stdin)?;
    Ok(command.stdin(Stdio::from(stdin)).output()?)
}

fn run(command: &mut Command, input: &[u8]) -> Result<Vec<u8>> {
    let output = captured(command, input)?;
    if !output.status.success() {
        return Err(invalid(format!(
            "{} failed ({}): {}",
            command.get_program().to_string_lossy(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(output.stdout)
}

fn output_file(path: &Path, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(parent_directory(path))?;
    write(temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path).map_err(|error| error.error)?;
    Ok(())
}

fn parent_directory(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn new_directory<T>(dest: &Path, build: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    require_unused_destination(dest)?;
    let temp = tempfile::tempdir_in(parent_directory(dest))?;
    let root = temp.path().join("result");
    fs::create_dir(&root)?;
    let result = build(&root)?;
    require_unused_destination(dest)?;
    durability::publish_directory(&root, dest)?;
    Ok(result)
}

fn require_unused_destination(dest: &Path) -> Result<()> {
    match fs::symlink_metadata(dest) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
        Ok(_) => Err(invalid(format!(
            "destination already exists: {}",
            dest.display()
        ))),
    }
}

fn portable_path(path: &str) -> Result<()> {
    if path.split('/').any(|part| {
        matches!(part, "" | "." | "..")
            || part.eq_ignore_ascii_case(".talos")
            || part.eq_ignore_ascii_case(".git")
            || part.contains(['\\', ':'])
            || part.chars().any(char::is_control)
    }) {
        return Err(invalid(format!("unsafe portable path '{path}'")));
    }
    Ok(())
}

fn safe_tree_link<'a>(path: &str, target: &'a [u8], links: &BTreeSet<&str>) -> Result<&'a str> {
    let invalid_target = || invalid(format!("unsafe symbolic link target at '{path}'"));
    let target = std::str::from_utf8(target).map_err(|_| invalid_target())?;
    if target.is_empty() || target.starts_with('/') || target.contains(['\\', '\0', ':']) {
        return Err(invalid_target());
    }
    let mut resolved: Vec<_> = path.split('/').collect();
    resolved.pop();
    for part in target.split('/') {
        match part {
            "" | "." => (),
            ".." if resolved.pop().is_some() => (),
            ".." => return Err(invalid_target()),
            part => {
                portable_path(part).map_err(|_| invalid_target())?;
                resolved.push(part);
                if links.contains(resolved.join("/").as_str()) {
                    return Err(invalid_target());
                }
            }
        }
    }
    Ok(target)
}

fn ensure_stage_lock(repo: &TalosRepo, path: &str) -> Result<()> {
    if let Some(lock) = repo.index.get_lock(path)? {
        if !repo.owns_lock(&lock.owner) || repo.read_head()?.0.as_deref() != Some(&lock.branch) {
            return Err(TalosError::PathLocked {
                path: path.into(),
                branch: lock.branch,
                owner: lock.owner,
            });
        }
    }
    Ok(())
}
