use super::*;

mod branches;
mod commit;
mod instants;
pub use instants::parse_cutoff;
mod log;
mod revisions;
pub use branches::BranchTracking;
mod reflog;
mod tags;

pub(in crate::repo) fn validate_ref_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name == "HEAD"
        || name.starts_with('-')
        || name.starts_with("refs/")
        || name.ends_with('.')
        || name.contains("..")
        || name.contains("@{")
        || name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c))
        || name
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(".lock"))
    {
        return Err(TalosError::InvalidOperation(format!(
            "invalid reference name '{name}'"
        )));
    }
    Ok(())
}
mod archaeology;
mod simulation_bisect;
