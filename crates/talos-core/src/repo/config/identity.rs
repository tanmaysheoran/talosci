use super::*;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct UserSection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

impl UserSection {
    pub fn is_empty(&self) -> bool {
        self.name.as_deref().map(str::trim).unwrap_or("").is_empty()
            && self
                .email
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
    }
}

pub fn validate_user_name(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(TalosError::InvalidOperation(
            "user.name cannot be empty".into(),
        ));
    }
    if trimmed.contains(['<', '>', '\n', '\r']) {
        return Err(TalosError::InvalidOperation(
            "user.name cannot contain '<', '>', or newlines".into(),
        ));
    }
    Ok(trimmed.to_string())
}

pub fn validate_user_email(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return Err(TalosError::InvalidOperation(
            "user.email must be a valid email without spaces".into(),
        ));
    }
    if trimmed.contains(['<', '>', '\n', '\r']) {
        return Err(TalosError::InvalidOperation(
            "user.email cannot contain '<', '>', or newlines".into(),
        ));
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err(TalosError::InvalidOperation(
            "user.email must contain '@'".into(),
        ));
    };
    if local.is_empty() || domain.is_empty() || domain.contains('@') {
        return Err(TalosError::InvalidOperation(
            "user.email must be a valid email address".into(),
        ));
    }
    Ok(trimmed.to_string())
}

pub fn format_author(name: Option<&str>, email: Option<&str>) -> Option<String> {
    let n = name.map(str::trim).filter(|s| !s.is_empty());
    let e = email.map(str::trim).filter(|s| !s.is_empty());
    match (n, e) {
        (Some(n), Some(e)) => Some(format!("{n} <{e}>")),
        (Some(n), None) => Some(n.to_string()),
        (None, Some(e)) => Some(e.to_string()),
        (None, None) => None,
    }
}
