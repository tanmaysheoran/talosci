import type { KeyboardEvent } from "react";
import { MenuButton, useMenu, type MenuItem, type OpenMenu } from "../../components/ui/Menu";
import { useListSelection } from "../../core/useListSelection";

interface RowMenuOptions<T> {
  rows: readonly T[];
  idOf: (row: T) => string;
  nameOf: (row: T) => string;
  plural: string;
  build: (picked: T[]) => MenuItem[];
  onOpen?: (row: T) => void;
  onKey?: (event: KeyboardEvent, row: T) => void;
}

export function useRowMenu<T>({ rows, idOf, nameOf, plural, build, onOpen, onKey }: RowMenuOptions<T>) {
  const menu = useMenu();
  const find = (id: string) => rows.find((row) => idOf(row) === id);
  const selection = useListSelection(rows.map(idOf), {
    onOpen: onOpen && ((id) => {
      const row = find(id);
      if (row) onOpen(row);
    }),
    onMenu: (id, element) => menu.openFrom(element, rowMenu(id)),
    onKey: (event, id) => {
      const row = find(id);
      if (row) onKey?.(event, row);
    },
  });

  function rowMenu(id: string): OpenMenu {
    const chosen = new Set(selection.selectForMenu(id));
    const picked = rows.filter((row) => chosen.has(idOf(row)));
    return { label: picked.length === 1 ? nameOf(picked[0]) : `${picked.length} ${plural}`, items: build(picked) };
  }

  return {
    rowProps: (id: string) => ({ ...selection.rowProps(id), onContextMenu: menu.contextMenuHandler(() => rowMenu(id)) }),
    button: (id: string, label: string) => <MenuButton label={label} build={() => rowMenu(id)} />,
  };
}
