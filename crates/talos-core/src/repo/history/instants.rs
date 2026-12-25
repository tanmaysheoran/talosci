use chrono::{DateTime, FixedOffset, Local, NaiveDate, NaiveDateTime, NaiveTime, SecondsFormat};

use super::*;

const MAX_OFFSET_MINUTES: i32 = 14 * 60;

pub(super) fn instant(timestamp: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(timestamp)
        .ok()
        .map(|time| time.with_timezone(&Utc))
}

/// Parse a history cutoff into the instant it names.
///
/// A value with an offset keeps it. Without one the value is UTC, and a year, month or date
/// alone starts at its first UTC midnight, so a query selects the same history in every location.
pub fn parse_cutoff(value: &str) -> Result<DateTime<Utc>> {
    let value = value.trim();
    if let Some(time) = instant(value) {
        return Ok(time);
    }
    let day = |text: &str| NaiveDate::parse_from_str(text, "%Y-%m-%d").ok();
    let date = match value.len() {
        4 => day(&format!("{value}-01-01")),
        7 => day(&format!("{value}-01")),
        10 => day(value),
        _ => None,
    };
    date.map(|date| date.and_time(NaiveTime::MIN))
        .or_else(|| {
            ["T", " "].iter().find_map(|separator| {
                ["%H:%M:%S%.f", "%H:%M"].iter().find_map(|clock| {
                    let format = format!("%Y-%m-%d{separator}{clock}");
                    NaiveDateTime::parse_from_str(value, &format).ok()
                })
            })
        })
        .map(|time| time.and_utc())
        .ok_or_else(|| {
            TalosError::InvalidOperation(format!(
                "invalid date '{value}'; use YYYY-MM-DD for midnight UTC or an RFC 3339 time \
                 such as 2026-12-24T14:30:00+05:30"
            ))
        })
}

fn stamp(now: DateTime<Utc>, offset: Option<FixedOffset>) -> String {
    match offset {
        Some(offset) => now
            .with_timezone(&offset)
            .to_rfc3339_opts(SecondsFormat::AutoSi, false),
        None => now.to_rfc3339(),
    }
}

impl TalosRepo {
    /// Record this UTC offset in snapshots created through this handle.
    ///
    /// Hosted requests use it for an offset the author chose to share. Other handles and
    /// projects are unaffected.
    pub fn set_author_offset(&mut self, minutes: i32) -> Result<()> {
        self.author_offset = Some(
            FixedOffset::east_opt(minutes.saturating_mul(60))
                .filter(|_| minutes.abs() <= MAX_OFFSET_MINUTES)
                .ok_or_else(|| {
                    TalosError::InvalidOperation(format!(
                        "author offset must be within {MAX_OFFSET_MINUTES} minutes of UTC"
                    ))
                })?,
        );
        Ok(())
    }

    pub(in crate::repo) fn author_timestamp(&self, author: &str) -> String {
        let now = Utc::now();
        let offset = self.author_offset.or_else(|| {
            (self.records_offset() && author == self.effective_author())
                .then(|| *now.with_timezone(&Local).offset())
        });
        stamp(now, offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(value: &str) -> DateTime<Utc> {
        instant(value).unwrap()
    }

    #[test]
    fn cutoffs_without_an_offset_are_utc() {
        for (value, expected) in [
            ("2026", "2026-01-01T00:00:00Z"),
            ("2026-12", "2026-12-01T00:00:00Z"),
            ("2026-12-24", "2026-12-24T00:00:00Z"),
            (" 2026-12-24 ", "2026-12-24T00:00:00Z"),
            ("2026-12-24T14:30", "2026-12-24T14:30:00Z"),
            ("2026-12-24 14:30:05", "2026-12-24T14:30:05Z"),
            ("2026-12-24T14:30:05.25", "2026-12-24T14:30:05.25Z"),
            ("2026-12-24T14:30:00+05:30", "2026-12-24T09:00:00Z"),
            ("2026-12-24T02:00:00-08:00", "2026-12-24T10:00:00Z"),
        ] {
            assert_eq!(parse_cutoff(value).unwrap(), at(expected), "{value}");
        }
    }

    #[test]
    fn unreadable_cutoffs_are_refused() {
        for value in [
            "",
            "yesterday",
            "2026-13",
            "2026-02-30",
            "24-12-2026",
            "14:30",
        ] {
            assert!(parse_cutoff(value).is_err(), "{value}");
        }
    }

    #[test]
    fn stamps_keep_the_instant_and_the_offset() {
        let now = at("2026-12-24T09:00:00.123456789Z");
        assert_eq!(stamp(now, None), "2026-12-24T09:00:00.123456789+00:00");
        for (minutes, expected) in [
            (330, "2026-12-24T14:30:00.123456789+05:30"),
            (-480, "2026-12-24T01:00:00.123456789-08:00"),
            (0, "2026-12-24T09:00:00.123456789+00:00"),
        ] {
            let text = stamp(now, FixedOffset::east_opt(minutes * 60));
            assert_eq!(text, expected);
            assert_eq!(at(&text), now);
        }
    }
}
