import { describe, expect, it } from "vitest";
import { parseAuthor } from "./author";

describe("parseAuthor", () => {
  it("extracts name and email from git-style author strings", () => {
    expect(parseAuthor("Ada Lovelace <ada@example.com>")).toEqual({
      name: "Ada Lovelace",
      email: "ada@example.com",
    });
  });

  it("handles bare names and bare bracketed emails", () => {
    expect(parseAuthor("maintainer")).toEqual({ name: "maintainer", email: null });
    expect(parseAuthor("<ada@example.com>")).toEqual({
      name: "ada@example.com",
      email: "ada@example.com",
    });
  });
});
