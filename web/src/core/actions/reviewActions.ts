import type { FileDiff, GateEval, ParamDiff } from "../../types";
import { toTsv } from "../copy";
import { menuGroups, type MenuItem } from "../menuModel";

export type ReviewSide = "base" | "head";

type Copy = (text: string, what: string) => void | Promise<unknown>;

export interface ParamRowRef {
  filePath: string;
  fileStatus: string;
  diff: ParamDiff;
}

const HEADERS = ["Key path", "Base", "Head", "Delta", "Delta %"];

export function copyValue(value: unknown): string {
  if (value === undefined) return "";
  if (typeof value === "string") return value;
  if (typeof value === "number") return String(value);
  return JSON.stringify(value);
}

export function paramCells({ key_path, old_value, new_value, numeric_delta, pct_delta }: ParamDiff): string[] {
  const computed = typeof old_value === "number" && typeof new_value === "number" ? new_value - old_value : undefined;
  return [
    key_path,
    copyValue(old_value),
    copyValue(new_value),
    copyValue(numeric_delta ?? computed),
    copyValue(pct_delta ?? undefined),
  ];
}

export function paramTable(diffs: readonly ParamDiff[]): string {
  return toTsv(HEADERS, diffs.map(paramCells));
}

function openItems(fileStatus: string, open: ((side: ReviewSide) => void) | undefined) {
  if (!open) return [];
  return (["base", "head"] as const).map((side) => ({
    id: `open-${side}`,
    label: `Open file at ${side}`,
    disabled: fileStatus === (side === "base" ? "added" : "removed") && `The file is not in the ${side} snapshot.`,
    onSelect: () => open(side),
  }));
}

export function paramRowMenu(rows: readonly ParamRowRef[], options: {
  copy: Copy;
  open?: (filePath: string, side: ReviewSide) => void;
}): MenuItem[] {
  const { copy, open } = options;
  if (rows.length > 1) {
    return menuGroups([
      {
        id: "copy-keys",
        label: `Copy ${rows.length} key paths`,
        onSelect: () => copy(rows.map(({ diff }) => diff.key_path).join("\n"), `${rows.length} key paths`),
      },
      {
        id: "copy-rows",
        label: `Copy ${rows.length} rows as table`,
        onSelect: () => copy(paramTable(rows.map(({ diff }) => diff)), `${rows.length} rows`),
      },
    ]);
  }
  const [{ filePath, fileStatus, diff }] = rows;
  const value = (side: ReviewSide) => {
    const held = side === "base" ? diff.old_value : diff.new_value;
    const missing = held === undefined || diff.change === (side === "base" ? "added" : "removed");
    return {
      id: `copy-${side}`,
      label: `Copy ${side} value`,
      disabled: missing && `There is no ${side} value.`,
      onSelect: () => copy(copyValue(held), `${side} value`),
    };
  };
  return menuGroups(
    openItems(fileStatus, open && ((side) => open(filePath, side))),
    [
      { id: "copy-key", label: "Copy key path", onSelect: () => copy(diff.key_path, "key path") },
      value("base"),
      value("head"),
      {
        id: "copy-row",
        label: "Copy row (tab separated)",
        onSelect: () => copy(toTsv(paramCells(diff), []), "row"),
      },
    ],
  );
}

export function fileGroupMenu(file: FileDiff, options: {
  isOpen: boolean;
  others: number;
  filtering: boolean;
  toggle: () => void;
  collapseOthers: () => void;
  copy: Copy;
  open?: (filePath: string, side: ReviewSide) => void;
}): MenuItem[] {
  const { isOpen, others, filtering, toggle, collapseOthers, copy, open } = options;
  const held = filtering && "Clear the filter first.";
  return menuGroups(
    [
      { id: "toggle", label: isOpen ? "Collapse" : "Expand", disabled: held, onSelect: toggle },
      others > 0 && { id: "collapse-others", label: "Collapse all others", disabled: held, onSelect: collapseOthers },
    ],
    openItems(file.status, open && ((side) => open(file.path, side))),
    [
      { id: "copy-path", label: "Copy path", onSelect: () => copy(file.path, "path") },
      {
        id: "copy-table",
        label: "Copy changes as table",
        onSelect: () => copy(paramTable(file.param_diffs ?? []), "table"),
      },
    ],
  );
}

export function gateMenu(gate: GateEval, copy: Copy): MenuItem[] {
  return menuGroups([
    { id: "copy-expression", label: "Copy expression", onSelect: () => copy(gate.expression, "expression") },
    {
      id: "copy-detail",
      label: "Copy detail",
      disabled: !gate.detail && "This gate has no detail.",
      onSelect: () => copy(gate.detail, "detail"),
    },
  ]);
}
