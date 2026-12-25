import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { UNRECORDED, formatOffset, formatTimestamp, localOffset } from "./timestamps";

beforeEach(() => { vi.stubEnv("TZ", "America/New_York"); });
afterEach(() => { vi.unstubAllEnvs(); });

describe("formatTimestamp", () => {
  const pune = "2026-12-24T14:30:00+05:30";

  it("shows one instant in each view with its offset", () => {
    expect(formatTimestamp(pune, "local")).toBe("2026-12-24 04:00 -05:00");
    expect(formatTimestamp(pune, "utc")).toBe("2026-12-24 09:00 +00:00");
    expect(formatTimestamp(pune, "author")).toBe("2026-12-24 14:30 +05:30");
    expect(formatTimestamp(pune, "utc", "seconds")).toBe("2026-12-24 09:00:00 +00:00");
  });

  it("says when an author offset is unavailable", () => {
    for (const value of ["2026-12-24T09:00:00.123456789+00:00", "2026-12-24T09:00:00Z"]) {
      expect(formatTimestamp(value, "author")).toBe(`2026-12-24 09:00 +00:00 (${UNRECORDED})`);
      expect(formatTimestamp(value, "utc")).toBe("2026-12-24 09:00 +00:00");
    }
  });

  it("crosses date boundaries", () => {
    expect(formatTimestamp("2026-12-24T02:00:00Z", "local")).toBe("2026-12-23 21:00 -05:00");
    expect(formatTimestamp("2026-12-31T20:00:00-08:00", "utc")).toBe("2027-01-01 04:00 +00:00");
  });

  it("uses the daylight saving offset of the instant", () => {
    expect(formatTimestamp("2026-03-08T06:59:00Z", "local")).toBe("2026-03-08 01:59 -05:00");
    expect(formatTimestamp("2026-03-08T07:00:00Z", "local")).toBe("2026-03-08 03:00 -04:00");
    expect(formatTimestamp("2026-11-01T05:30:00Z", "local")).toBe("2026-11-01 01:30 -04:00");
    expect(formatTimestamp("2026-11-01T06:30:00Z", "local")).toBe("2026-11-01 01:30 -05:00");
  });

  it("returns unreadable values unchanged", () => {
    for (const value of ["", "yesterday", "2026-12-24", "2026-12-24T09:00:00", "2026-13-40T99:00:00Z"]) {
      expect(formatTimestamp(value, "local")).toBe(value);
    }
  });
});

describe("offsets", () => {
  it("formats hours and partial hours", () => {
    expect([0, 330, -480, 345, -210].map(formatOffset))
      .toEqual(["+00:00", "+05:30", "-08:00", "+05:45", "-03:30"]);
  });

  it("reads the browser offset east of UTC", () => {
    expect(localOffset(new Date("2026-07-01T00:00:00Z"))).toBe(-240);
    vi.stubEnv("TZ", "UTC");
    expect(Object.is(localOffset(new Date("2026-07-01T00:00:00Z")), 0)).toBe(true);
  });
});
