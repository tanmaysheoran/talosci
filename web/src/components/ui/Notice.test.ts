import { describe, expect, it } from "vitest";
import { noticeReducer, type NoticeEvent } from "./Notice";

describe("notices", () => {
  const show = (id: number, tone: "info" | "error"): NoticeEvent => ({ type: "show", tone, entry: { id, message: `${id}` } });
  const empty = { info: null, error: null };

  it("keeps an error behind a later info line until it is dismissed", () => {
    const both = [show(1, "error"), show(2, "info")].reduce(noticeReducer, empty);
    expect([both.error?.id, both.info?.id]).toEqual([1, 2]);
    const cleared = noticeReducer(both, { type: "dismiss", id: 2 });
    expect([cleared.error?.id, cleared.info]).toEqual([1, null]);
    expect(noticeReducer(cleared, { type: "dismiss", id: 1 })).toEqual(empty);
  });

  it("shows a new error at once and ignores a stale dismissal", () => {
    const state = [show(1, "info"), show(2, "error")].reduce(noticeReducer, empty);
    expect([state.info, state.error?.id]).toEqual([null, 2]);
    expect(noticeReducer(state, { type: "dismiss", id: 1 })).toBe(state);
  });
});
