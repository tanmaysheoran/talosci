import { toTsv } from "../../core/copy";
import type { ScenePart } from "../../core/formatPreview";
import type { MenuGroup } from "../../core/menuModel";
import { COMMAND_KEYS } from "../../components/cad/viewportKeys";
import { hideOtherParts, SOURCE_HIDDEN, UNASSIGNED, type PartSet } from "./partVisibility";

export interface PartCommands {
  focus: (parts: number[]) => void;
  copy: (text: string, what: string) => Promise<void>;
  setHidden: (change: { hide: number[] } | { show: number[] } | { only: number[] } | "none") => void;
}

export interface PartTarget {
  parts: readonly ScenePart[];
  chosen: number[];
  hidden: PartSet;
  hasSurface: boolean;
  /** Whether some triangles belong to no part. */
  hasUnassigned: boolean;
}

export function partFacts(part: ScenePart, count: (value: number) => string = String): [string, string][] {
  const facts: [string, string][] = [["Source ID", part.id], ["Material", part.material ?? "Unspecified"]];
  if (part.triangle_count > 0) facts.push(["Triangles", count(part.triangle_count)]);
  for (const [name, value] of Object.entries(part.properties ?? {})) {
    if (name === SOURCE_HIDDEN) continue;
    facts.push([name, value === null ? "Unspecified" : String(value)]);
  }
  return facts;
}

export function propertyTable(parts: readonly ScenePart[]): string {
  const rows = parts.map((part) => ({ part, facts: new Map([["Name", part.name], ...partFacts(part)]) }));
  if (rows.length === 1) return toTsv(["Property", "Value"], [...rows[0].facts]);
  const columns = [...new Set(rows.flatMap(({ facts }) => [...facts.keys()]))];
  return toTsv(columns, rows.map(({ facts }) => columns.map((column) => facts.get(column) ?? "")));
}

function plural(count: number, noun: string): string {
  return `${count.toLocaleString()} ${noun}${count === 1 ? "" : "s"}`;
}

export function partGroups(
  { parts, chosen, hidden, hasSurface, hasUnassigned }: PartTarget, { focus, copy, setHidden }: PartCommands,
): MenuGroup[] {
  const several = chosen.length > 1;
  const named = (verb: string, count: number, noun = "part") => several && count ? `${verb} ${plural(count, noun)}` : verb;
  const chosenParts = chosen.map((index) => parts[index]);
  const copies: MenuGroup = [
    {
      id: "copy-name",
      label: several ? named("Copy", chosen.length, "name") : "Copy name",
      onSelect: () => copy(chosenParts.map(({ name }) => name).join("\n"), several ? plural(chosen.length, "name") : "name"),
    },
    {
      id: "copy-properties",
      label: "Copy properties",
      onSelect: () => copy(propertyTable(chosenParts), several ? `properties of ${plural(chosen.length, "part")}` : "properties"),
    },
  ];
  if (!hasSurface) return [copies];

  const surfaces = chosen.filter((index) => parts[index].triangle_count > 0);
  const shown = surfaces.filter((index) => !hidden.has(index));
  const noSurface = !surfaces.length && (several ? "These parts have no surface" : "This part has no surface");
  const others = [...hideOtherParts(parts.length, chosen)]
    .some((index) => !hidden.has(index) && (index === UNASSIGNED ? hasUnassigned : parts[index].triangle_count > 0));
  return [
    [{
      id: "focus", label: named("Focus", shown.length), hint: COMMAND_KEYS.focus,
      disabled: noSurface || (!shown.length && "Show it first"), onSelect: () => focus(shown),
    }],
    copies,
    [
      surfaces.length > 0 && !shown.length
        ? { id: "show", label: named("Show", surfaces.length), onSelect: () => setHidden({ show: surfaces }) }
        : { id: "hide", label: named("Hide", shown.length), hint: COMMAND_KEYS.hide, disabled: noSurface, onSelect: () => setHidden({ hide: shown }) },
      {
        id: "hide-others", label: "Hide others", hint: COMMAND_KEYS.hideOthers,
        disabled: noSurface || (!others && shown.length === surfaces.length && "Nothing else is visible"),
        onSelect: () => setHidden({ only: chosen }),
      },
      {
        id: "show-all", label: "Show all", hint: COMMAND_KEYS.showAll,
        disabled: !hidden.size && "Nothing is hidden", onSelect: () => setHidden("none"),
      },
    ],
  ];
}
