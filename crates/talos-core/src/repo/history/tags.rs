use super::*;
use crate::index::TagInfo;

impl TalosRepo {
    /// Create a lightweight or annotated tag without replacing an existing tag.
    pub fn tag_create(
        &self,
        name: &str,
        start_rev: Option<&str>,
        message: Option<&str>,
    ) -> Result<Hash> {
        self.tag_create_as(name, start_rev, message, None)
    }

    pub fn tag_create_as(
        &self,
        name: &str,
        start_rev: Option<&str>,
        message: Option<&str>,
        actor: Option<&str>,
    ) -> Result<Hash> {
        validate_ref_name(name)?;
        let _guard = self.write_lock()?;
        let target = self.resolve_rev(start_rev.unwrap_or("HEAD"))?;
        self.confirm_snapshot(&target, Scope::Local)?;
        self.index.create_tag(
            name,
            &target,
            actor.unwrap_or(&self.effective_author()),
            message,
        )?;
        self.flush_pending_ref_audit()?;
        Ok(target)
    }

    pub fn tag_delete(&self, name: &str) -> Result<()> {
        let _guard = self.write_lock()?;
        if !self.index.delete_tag(name, &self.effective_author())? {
            return Err(TalosError::RefNotFound(name.to_string()));
        }
        self.flush_pending_ref_audit()
    }

    pub fn tag_list(&self) -> Result<Vec<TagInfo>> {
        self.index.list_tags()
    }
}
