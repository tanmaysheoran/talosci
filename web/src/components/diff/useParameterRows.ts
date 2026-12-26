import { useEffect, useRef, useState, type FocusEvent } from "react";
import { paramRowMenu, type ParamRowRef, type ReviewSide } from "../../core/actions/reviewActions";
import { useCopy } from "../../core/copy";
import { useShortcut } from "../../core/shortcuts";
import { useListSelection } from "../../core/useListSelection";
import type { FileDiff } from "../../types";
import { useMenu, type OpenMenu } from "../ui/Menu";
import { rowId, stepChange, type OrderedFile } from "./parameterOrder";
import type { RowAccess } from "./ParameterRowParts";

export function useParameterRows({ files, isOpen, open, onOpenFile }: {
  files: OrderedFile[];
  isOpen: (file: FileDiff) => boolean;
  open: (file: FileDiff) => void;
  onOpenFile?: (filePath: string, side: ReviewSide) => void;
}) {
  const menu = useMenu();
  const copy = useCopy();
  const container = useRef<HTMLDivElement>(null);
  const cursor = useRef("");
  const [pending, setPending] = useState("");

  const all = new Map<string, ParamRowRef & { file: FileDiff }>();
  for (const { file, groups } of files) {
    for (const { rows } of groups) {
      for (const { diff } of rows) {
        all.set(rowId(file.path, diff.key_path), { file, filePath: file.path, fileStatus: file.status, diff });
      }
    }
  }
  const ids = [...all.keys()];
  const visible = ids.filter((id) => isOpen(all.get(id)!.file));

  const rowElement = (id: string) =>
    container.current?.querySelector<HTMLElement>(`[data-row-id="${CSS.escape(id)}"]`) ?? null;

  const rowMenu = (id: string): OpenMenu => {
    const chosen = selection.selectForMenu(id).map((each) => all.get(each)!);
    return {
      label: chosen.length === 1 ? chosen[0].diff.key_path : `${chosen.length} parameters`,
      items: paramRowMenu(chosen, { copy, open: onOpenFile }),
    };
  };

  const selection = useListSelection(visible, {
    onOpen: (id) => rowElement(id)?.querySelector<HTMLButtonElement>(".param-expand-btn")?.click(),
    onMenu: (id, element) => menu.openFrom(element, rowMenu(id)),
  });

  const reveal = (id: string) => {
    const element = rowElement(id);
    if (!element) return false;
    element.focus({ preventScroll: true });
    element.scrollIntoView({ block: "center" });
    return true;
  };

  useEffect(() => {
    if (pending && reveal(pending)) setPending("");
  });

  const move = (step: 1 | -1) => {
    const next = stepChange(ids.length, ids.indexOf(cursor.current), step);
    if (next === null) return;
    const id = ids[next];
    cursor.current = id;
    if (!reveal(id)) {
      open(all.get(id)!.file);
      setPending(id);
    }
  };
  useShortcut("n", "Next change", () => move(1), ids.length > 0);
  useShortcut("p", "Previous change", () => move(-1), ids.length > 0);

  return {
    container,
    onFocus: (event: FocusEvent) => {
      const id = (event.target as Element).closest<HTMLElement>("[data-row-id]")?.dataset.rowId;
      if (id) cursor.current = id;
    },
    access: (id: string): RowAccess => ({
      ...selection.rowProps(id),
      onContextMenu: menu.contextMenuHandler(() => rowMenu(id)),
      menu: () => rowMenu(id),
    }),
  };
}
