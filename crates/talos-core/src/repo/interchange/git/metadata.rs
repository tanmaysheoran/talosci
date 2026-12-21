use super::*;
use crate::index::TagAnnotation;
use chrono::{DateTime, FixedOffset};

pub(super) fn import_git_tag(
    root: &Path,
    id: &str,
    kind: &str,
) -> Result<Option<(String, Option<TagAnnotation>)>> {
    if kind == "commit" {
        return Ok(Some((id.into(), None)));
    }
    if kind != "tag" {
        return Ok(None);
    }
    let raw = git(root, &["cat-file", "tag", id], &[])?;
    let Some((header, message)) = text(&raw)?.split_once("\n\n") else {
        return Err(invalid("malformed Git tag"));
    };
    let mut lines = header.lines();
    let commit = lines
        .next()
        .and_then(|line| line.strip_prefix("object "))
        .ok_or_else(|| invalid("malformed Git tag object"))?;
    if lines.next() != Some("type commit") {
        return Ok(None);
    }
    let identity = lines
        .find_map(|line| line.strip_prefix("tagger "))
        .ok_or_else(|| invalid("missing Git tagger"))?;
    let (creator, created_at) = git_identity(identity)?;
    let message = message
        .split("\n-----BEGIN PGP SIGNATURE-----")
        .next()
        .unwrap_or(message);
    let message = message
        .split("\n-----BEGIN SSH SIGNATURE-----")
        .next()
        .unwrap_or(message);
    Ok(Some((
        commit.into(),
        Some(TagAnnotation {
            creator,
            created_at,
            message: message.into(),
        }),
    )))
}

pub(super) fn git_identity(input: &str) -> Result<(String, String)> {
    let mut pieces = input.rsplitn(3, ' ');
    let timezone = pieces.next().unwrap_or_default();
    let seconds = pieces
        .next()
        .and_then(|part| part.parse::<i64>().ok())
        .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
        .ok_or_else(|| invalid("invalid Git timestamp"))?;
    let who = pieces
        .next()
        .ok_or_else(|| invalid("invalid Git identity"))?;
    if timezone.len() != 5 || !timezone.is_ascii() {
        return Err(invalid("invalid Git timezone"));
    }
    let hours = timezone[1..3]
        .parse::<i32>()
        .map_err(|_| invalid("invalid Git timezone"))?;
    let minutes = timezone[3..]
        .parse::<i32>()
        .map_err(|_| invalid("invalid Git timezone"))?;
    let offset = match timezone.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return Err(invalid("invalid Git timezone sign")),
    };
    let zone = FixedOffset::east_opt(offset * (hours * 3600 + minutes * 60))
        .filter(|_| minutes < 60)
        .ok_or_else(|| invalid("invalid Git timezone"))?;
    Ok((who.into(), seconds.with_timezone(&zone).to_rfc3339()))
}

pub(super) fn export_identity(author: &str, timestamp: &str) -> Result<String> {
    let clean = author.replace(['\n', '\r', '\0'], "");
    let identity = if clean.ends_with('>') && clean.rsplit_once(" <").is_some() {
        clean
    } else {
        format!("{} <talos@localhost>", clean.replace(['<', '>'], ""))
    };
    let time = DateTime::parse_from_rfc3339(timestamp)
        .map_err(|e| invalid(format!("invalid Talos timestamp: {e}")))?;
    Ok(format!(
        "{identity} {} {}",
        time.timestamp(),
        time.format("%z")
    ))
}
