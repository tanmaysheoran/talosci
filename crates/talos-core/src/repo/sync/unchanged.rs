use super::*;
use crate::remote::validate_ref;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TipStatus {
    Same,
    Different,
    Untracked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TipObservation {
    pub status: TipStatus,
    pub verified: bool,
    pub remote: String,
    pub branch: String,
    pub expected: Option<Hash>,
    pub observed: Hash,
}

impl TalosRepo {
    pub fn observe_remote_tip(&self, remote: &str, branch: &str) -> Result<TipObservation> {
        let reference = format!("refs/heads/{branch}");
        validate_ref(&reference)?;
        let url = self.get_remote(remote)?.url;
        let backend = self.native_remote_backend(remote, false)?;
        let expected = self.get_ref(&format!("refs/remotes/{remote}/{branch}"))?;
        let observed = backend
            .get_ref(&reference)?
            .ok_or_else(|| TalosError::RefNotFound(format!("{remote}/{branch}")))?;
        self.compare_remote_tip(remote, &url, branch, expected.as_ref(), &observed)
    }

    pub fn compare_remote_tip(
        &self,
        remote: &str,
        url: &str,
        branch: &str,
        expected: Option<&Hash>,
        observed: &Hash,
    ) -> Result<TipObservation> {
        validate_ref(&format!("refs/heads/{branch}"))?;
        if self.get_remote(remote)?.url != url {
            return Err(TalosError::InvalidOperation(format!(
                "remote '{remote}' changed during the tip check; retry"
            )));
        }
        let current = self.get_ref(&format!("refs/remotes/{remote}/{branch}"))?;
        if current.as_ref() != expected {
            return Err(TalosError::InvalidOperation(format!(
                "tracking ref '{remote}/{branch}' changed during the tip check; retry"
            )));
        }
        let status = match current {
            None => TipStatus::Untracked,
            Some(tip) if tip == *observed => TipStatus::Same,
            Some(_) => TipStatus::Different,
        };
        Ok(TipObservation {
            status,
            verified: false,
            remote: remote.into(),
            branch: branch.into(),
            expected: current,
            observed: *observed,
        })
    }
}
