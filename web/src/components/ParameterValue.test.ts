import { describe, expect, it } from "vitest";
import { formatScalar, isNumericGrid, isRecordArray, parseStructuredText } from "./ParameterValue";

describe("ParameterValue helpers", () => {
  it("parses JSON grids and Python-literal record arrays without eval", () => {
    const jsonGrid = parseStructuredText("[[0.068499, 0.069382], [0.068484, 0.069367]]");
    expect(jsonGrid).toEqual({
      ok: true,
      value: [[0.068499, 0.069382], [0.068484, 0.069367]],
    });

    const pythonRecords = parseStructuredText(
      "[{'cd': 0.068499, 'active': True, 'note': None, 'tag': 'run\\'1'}]",
    );
    expect(pythonRecords).toEqual({
      ok: true,
      value: [{ cd: 0.068499, active: true, note: null, tag: "run'1" }],
    });

    expect(parseStructuredText("not structured text")).toEqual({ ok: false });
    expect(parseStructuredText("[invalid + syntax]")).toEqual({ ok: false });
  });

  it("identifies numeric grids, record arrays, and formats scalars cleanly", () => {
    expect(isNumericGrid([[1, 2], [3, 4]])).toBe(true);
    expect(isNumericGrid([[1, 2], [3]])).toBe(false);
    expect(isNumericGrid([])).toBe(false);

    expect(isRecordArray([{ a: 1, b: "x" }, { a: 2, b: null }])).toBe(true);
    expect(isRecordArray([{ a: [1, 2] }])).toBe(false);

    expect(formatScalar(null)).toBe("—");
    expect(formatScalar(undefined)).toBe("—");
    expect(formatScalar(16)).toBe("16");
    expect(formatScalar(0.109709)).toBe("0.10971");
  });
});
