import { describe, expect, it } from "vitest";
import { initialValues, missingField, stemRange, type FormField } from "./FormDialog";

describe("form dialog fields", () => {
  it.each([
    ["wing.stl", "wing"],
    ["cad/rev.2/wing.v3.step", "wing.v3"],
    ["mesh.tar.gz", "mesh"],
    [".gitignore", ".gitignore"],
    ["Makefile", "Makefile"],
    ["cad/", ""],
  ])("selects the stem of %s", (value, stem) => {
    expect(value.slice(...stemRange(value))).toBe(stem);
  });

  const fields: FormField[] = [
    { name: "name", label: "Name", required: true },
    { name: "kind", label: "Kind", options: [{ value: "step", label: "STEP" }, { value: "stl", label: "STL" }] },
  ];

  it("starts a choice at the option the browser shows", () => {
    expect(initialValues(fields)).toEqual({ name: "", kind: "step" });
  });

  it("reports the first required field left blank", () => {
    expect(missingField(fields, { name: "  ", kind: "stl" })?.label).toBe("Name");
    expect(missingField(fields, { name: "a", kind: "" })).toBeUndefined();
  });
});
