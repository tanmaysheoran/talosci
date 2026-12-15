import { describe, expect, it } from "vitest";
import { createEventDeduper, type RunEvent } from "./api";

const makeEvent = (seq?: number, metaSeq?: number): RunEvent => ({
  seq,
  timestamp: "2026-12-14T00:00:00Z",
  level: "info",
  type: "output",
  message: `msg-${seq ?? metaSeq ?? "none"}`,
  meta: metaSeq !== undefined ? { seq: metaSeq } : undefined,
});

describe("createEventDeduper", () => {
  it("drops events with previously seen sequence numbers", () => {
    const accept = createEventDeduper(0);
    expect(accept(makeEvent(1))).toBe(true);
    expect(accept(makeEvent(2))).toBe(true);
    expect(accept(makeEvent(2))).toBe(false);
    expect(accept(makeEvent(1))).toBe(false);
    expect(accept(makeEvent(3))).toBe(true);
  });

  it("supports initial cursor and meta.seq", () => {
    const accept = createEventDeduper(5);
    expect(accept(makeEvent(undefined, 4))).toBe(false);
    expect(accept(makeEvent(undefined, 5))).toBe(false);
    expect(accept(makeEvent(undefined, 6))).toBe(true);
    expect(accept(makeEvent())).toBe(true);
  });
});
