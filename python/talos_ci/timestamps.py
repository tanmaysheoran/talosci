"""Show recorded RFC 3339 timestamps in a chosen time zone."""

from __future__ import annotations

from datetime import UTC, datetime
from enum import StrEnum


class TimeZoneView(StrEnum):
    LOCAL = "local"
    UTC = "utc"
    AUTHOR = "author"


UNRECORDED = "UTC, or author offset not recorded"


def format_timestamp(value: str, view: TimeZoneView = TimeZoneView.LOCAL) -> str:
    """Return the instant with an explicit offset, or the stored text if it is unreadable."""
    try:
        recorded = datetime.fromisoformat(value)
    except ValueError:
        return value
    if recorded.tzinfo is None:
        return value
    if view is TimeZoneView.LOCAL:
        shown = recorded.astimezone()
    elif view is TimeZoneView.UTC:
        shown = recorded.astimezone(UTC)
    else:
        shown = recorded
    date, clock = shown.isoformat(timespec="seconds").split("T")
    text = f"{date} {clock[:8]} {clock[8:]}"
    if view is TimeZoneView.AUTHOR and not recorded.utcoffset():
        text += f" ({UNRECORDED})"
    return text
