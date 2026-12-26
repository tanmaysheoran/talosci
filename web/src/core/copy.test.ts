import { expect, it } from "vitest";
import { toTsv } from "./copy";

it("writes one line per row with a header", () => {
  expect(toTsv(["Path", "Size"], [["a/b.stl", "12"], ["c.stl", ""]])).toBe("Path\tSize\na/b.stl\t12\nc.stl\t");
});

it("keeps a cell in its column when it contains tabs or line breaks", () => {
  expect(toTsv(["Message"], [["first\r\nsecond\tthird"]])).toBe("Message\nfirst second third");
});
