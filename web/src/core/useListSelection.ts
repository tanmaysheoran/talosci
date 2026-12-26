import { useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { FocusEventHandler, KeyboardEvent, KeyboardEventHandler, MouseEvent, MouseEventHandler } from "react";
import {
  initialSelection,
  selectedInOrder,
  selectionReducer,
  type ListSelectionEvent,
  type ListSelectionState,
} from "./listSelection";
import { isTypingTarget } from "./shortcuts";

export interface ListSelectionOptions {
  onOpen?: (id: string) => void;
  onMenu?: (id: string, element: HTMLElement) => void;
  onKey?: (event: KeyboardEvent, id: string) => void;
}

export interface ListRowProps {
  tabIndex: number;
  "aria-selected": boolean;
  "data-row-id": string;
  onClick: MouseEventHandler;
  onMouseDown: MouseEventHandler;
  onKeyDown: KeyboardEventHandler;
  onFocus: FocusEventHandler;
}

export interface ListSelection {
  selected: ReadonlySet<string>;
  isSelected(id: string): boolean;
  rowProps(id: string): ListRowProps;
  selectForMenu(id: string): string[];
  toggle(id: string): void;
  selectAll(): void;
  clear(): void;
}

const CONTROLS = "a, button, input, select, textarea, label, summary, [contenteditable], [role=button], [role=checkbox]";
const MOVES: Record<string, "previous" | "next" | "first" | "last"> = {
  ArrowUp: "previous",
  ArrowDown: "next",
  Home: "first",
  End: "last",
};
const NOTHING: ReadonlySet<string> = new Set();

function controlWithin(row: Element, target: EventTarget): Element | null {
  const control = target instanceof Element ? target.closest(CONTROLS) : null;
  return control && control !== row && row.contains(control) ? control : null;
}

function hasSelectedText(row: Element): boolean {
  const selection = window.getSelection();
  return Boolean(selection && !selection.isCollapsed && selection.toString().trim())
    && selection!.containsNode(row, true);
}

function findRow(list: Element | null, id: string): HTMLElement | null {
  const selector = `[data-row-id="${CSS.escape(id)}"]`;
  for (let scope = list; scope; scope = scope.parentElement) {
    const row = scope.querySelector<HTMLElement>(selector);
    if (row) return row;
  }
  return null;
}

function focusRow(list: Element | null, id: string | null): void {
  const row = id === null ? null : findRow(list, id);
  row?.focus({ preventScroll: true });
  row?.scrollIntoView({ block: "nearest" });
}

function lostFocusList(previous: ListSelectionState, next: ListSelectionState): Element | null {
  const row = document.activeElement?.closest<HTMLElement>("[data-row-id]");
  const id = row?.dataset.rowId;
  if (!row || id === undefined || !previous.order.includes(id) || next.order.includes(id)) return null;
  return row.parentElement;
}

export function useListSelection(ids: readonly string[], options: ListSelectionOptions = {}): ListSelection {
  const [state, setState] = useState(() => initialSelection(ids));
  const current = selectionReducer(state, { type: "order", ids });
  const orphaned = current === state ? null : lostFocusList(state, current);
  const latest = useRef(current);
  const handlers = useRef(options);

  useLayoutEffect(() => {
    handlers.current = options;
    latest.current = current;
    if (current === state) return;
    setState(current);
    if (orphaned && document.activeElement === document.body) focusRow(orphaned, current.active);
  });

  const apply = useCallback((event: ListSelectionEvent) => {
    latest.current = selectionReducer(latest.current, event);
    setState(latest.current);
    return latest.current;
  }, []);

  const selectForMenu = useCallback((id: string) => selectedInOrder(apply({ type: "menu", id })), [apply]);
  const toggle = useCallback((id: string) => void apply({ type: "toggle", id }), [apply]);
  const selectAll = useCallback(() => void apply({ type: "all" }), [apply]);
  const clear = useCallback(() => void apply({ type: "clear" }), [apply]);

  const onClick = useCallback((event: MouseEvent, id: string) => {
    const row = event.currentTarget as HTMLElement;
    if (event.defaultPrevented || !row.contains(event.target as Node) || controlWithin(row, event.target)) return;
    const toggles = event.ctrlKey || event.metaKey;
    if (!toggles && !event.shiftKey && hasSelectedText(row)) return;
    apply({ type: "click", id, toggle: toggles, extend: event.shiftKey });
    row.focus({ preventScroll: true });
  }, [apply]);

  const onMouseDown = useCallback((event: MouseEvent) => {
    if (event.button === 0 && event.shiftKey && !controlWithin(event.currentTarget, event.target)) {
      event.preventDefault();
    }
  }, []);

  const onKeyDown = useCallback((event: KeyboardEvent, id: string) => {
    const row = event.currentTarget as HTMLElement;
    if (event.defaultPrevented || !row.contains(event.target as Node) || isTypingTarget(event.target)) return;
    const { key, shiftKey } = event;
    const mod = event.ctrlKey || event.metaKey;
    if ((key === "Enter" || key === " ") && controlWithin(row, event.target)) return;

    handlers.current.onKey?.(event, id);
    if (event.defaultPrevented || event.altKey) return;

    if (key in MOVES) {
      const next = apply({ type: "move", to: MOVES[key], from: id, extend: shiftKey, keep: mod });
      focusRow(row.parentElement, next.active);
    } else if (key === " " && !shiftKey) {
      apply({ type: "toggle", id });
    } else if (key.toLowerCase() === "a" && mod && !shiftKey) {
      apply({ type: "all" });
    } else if (key === "Escape" && latest.current.selected.size > 0) {
      apply({ type: "clear" });
    } else if (key === "Enter" && !mod && !shiftKey && handlers.current.onOpen) {
      if (!event.repeat) handlers.current.onOpen(id);
    } else if ((key === "ContextMenu" || (key === "F10" && shiftKey)) && handlers.current.onMenu) {
      apply({ type: "menu", id });
      handlers.current.onMenu(id, row);
    } else {
      return;
    }
    event.preventDefault();
  }, [apply]);

  const selected = ids.length === 0 ? NOTHING : current.selected;
  const tabStop = current.active !== null && ids.includes(current.active) ? current.active : ids[0];

  return useMemo(() => ({
    selected,
    isSelected: (id: string) => selected.has(id),
    rowProps: (id: string) => ({
      tabIndex: id === tabStop ? 0 : -1,
      "aria-selected": selected.has(id),
      "data-row-id": id,
      onClick: (event: MouseEvent) => onClick(event, id),
      onMouseDown,
      onKeyDown: (event: KeyboardEvent) => onKeyDown(event, id),
      onFocus: () => void apply({ type: "focus", id }),
    }),
    selectForMenu,
    toggle,
    selectAll,
    clear,
  }), [selected, tabStop, onClick, onMouseDown, onKeyDown, apply, selectForMenu, toggle, selectAll, clear]);
}
