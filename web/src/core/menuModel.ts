export interface MenuAction {
  id: string;
  label: string;
  onSelect: () => void | Promise<unknown>;
  hint?: string;
  danger?: boolean;
  disabled?: string | false;
  checked?: boolean;
}

export type MenuItem = MenuAction | { separator: true } | { heading: string };
export type MenuGroup = (MenuAction | false | null | undefined)[];

export interface OpenMenu {
  label: string;
  items: MenuItem[];
}

export function isMenuAction(item: MenuItem): item is MenuAction {
  return "onSelect" in item;
}

export function menuGroups(...groups: MenuGroup[]): MenuItem[] {
  const items: MenuItem[] = [];
  for (const group of groups) {
    const actions = group.filter((item): item is MenuAction => Boolean(item));
    if (actions.length === 0) continue;
    if (items.length > 0) items.push({ separator: true });
    items.push(...actions);
  }
  return items;
}

export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface Size {
  width: number;
  height: number;
}

const EDGE = 6;

function clamp(value: number, size: number, limit: number): number {
  return Math.max(EDGE, Math.min(value, limit - size - EDGE));
}

export function placeMenu(anchor: Box, menu: Size, viewport: Size): { left: number; top: number } {
  const overflowsRight = anchor.left + menu.width > viewport.width - EDGE;
  const left = overflowsRight ? anchor.right - menu.width : anchor.left;
  const fitsBelow = anchor.bottom + menu.height <= viewport.height - EDGE;
  const fitsAbove = anchor.top - menu.height >= EDGE;
  const top = !fitsBelow && fitsAbove ? anchor.top - menu.height : anchor.bottom;
  return {
    left: clamp(left, menu.width, viewport.width),
    top: clamp(top, menu.height, viewport.height),
  };
}

export function stepIndex(key: string, current: number, count: number): number | null {
  if (count === 0) return null;
  switch (key) {
    case "ArrowDown":
      return current < 0 ? 0 : (current + 1) % count;
    case "ArrowUp":
      return current < 0 ? count - 1 : (current - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

export function typeAheadIndex(labels: readonly string[], typed: string, current: number): number | null {
  const query = typed.toLowerCase();
  if (!query) return null;
  const repeated = [...query].every((letter) => letter === query[0]);
  const search = repeated ? query[0] : query;
  const start = repeated ? current + 1 : Math.max(current, 0);
  for (let offset = 0; offset < labels.length; offset += 1) {
    const index = (start + offset) % labels.length;
    if (labels[index].toLowerCase().startsWith(search)) return index;
  }
  return null;
}
