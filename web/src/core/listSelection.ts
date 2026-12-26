export interface ListSelectionState {
  order: readonly string[];
  selected: ReadonlySet<string>;
  anchor: string | null;
  active: string | null;
}

export type ListSelectionEvent =
  | { type: "click"; id: string; toggle?: boolean; extend?: boolean }
  | { type: "move"; to: "previous" | "next" | "first" | "last"; from: string; extend?: boolean; keep?: boolean }
  | { type: "toggle"; id: string }
  | { type: "focus"; id: string }
  | { type: "menu"; id: string }
  | { type: "all" }
  | { type: "clear" }
  | { type: "order"; ids: readonly string[] };

export function initialSelection(ids: readonly string[]): ListSelectionState {
  return { order: ids, selected: new Set(), anchor: null, active: null };
}

function range(order: readonly string[], from: string, to: string): string[] {
  const start = order.indexOf(from);
  const end = order.indexOf(to);
  if (start < 0) return [to];
  return order.slice(Math.min(start, end), Math.max(start, end) + 1);
}

function toggled(selected: ReadonlySet<string>, id: string): Set<string> {
  const next = new Set(selected);
  if (!next.delete(id)) next.add(id);
  return next;
}

function extendTo(state: ListSelectionState, id: string, from: string, add: boolean): ListSelectionState {
  const anchor = state.anchor ?? from;
  const ids = range(state.order, anchor, id);
  return { ...state, selected: new Set(add ? [...state.selected, ...ids] : ids), anchor, active: id };
}

function nearestSurvivor(order: readonly string[], lost: string, ids: ReadonlySet<string>): string | null {
  const index = order.indexOf(lost);
  if (index < 0) return null;
  return order.slice(index + 1).find((id) => ids.has(id))
    ?? order.slice(0, index).filter((id) => ids.has(id)).at(-1)
    ?? null;
}

function sameIds(a: readonly string[], b: readonly string[]): boolean {
  return a === b || (a.length === b.length && a.every((id, index) => id === b[index]));
}

function reorder(state: ListSelectionState, ids: readonly string[]): ListSelectionState {
  if (ids.length === 0 || sameIds(ids, state.order)) return state;
  const present = new Set(ids);
  const kept = [...state.selected].filter((id) => present.has(id));
  const { anchor, active } = state;
  return {
    order: ids,
    selected: kept.length === state.selected.size ? state.selected : new Set(kept),
    anchor: anchor !== null && present.has(anchor) ? anchor : null,
    active: active === null || present.has(active) ? active : nearestSurvivor(state.order, active, present),
  };
}

export function selectionReducer(state: ListSelectionState, event: ListSelectionEvent): ListSelectionState {
  const { order } = state;
  switch (event.type) {
    case "click":
      if (event.extend) return extendTo(state, event.id, state.active ?? event.id, Boolean(event.toggle));
      return {
        ...state,
        selected: event.toggle ? toggled(state.selected, event.id) : new Set([event.id]),
        anchor: event.id,
        active: event.id,
      };
    case "move": {
      const index = order.indexOf(event.from);
      const target = {
        previous: Math.max(index - 1, 0),
        next: Math.min(index + 1, order.length - 1),
        first: 0,
        last: order.length - 1,
      }[event.to];
      const id = order[target];
      if (id === undefined) return state;
      if (event.extend) return extendTo(state, id, event.from, false);
      if (event.keep) return { ...state, active: id };
      return { ...state, selected: new Set([id]), anchor: id, active: id };
    }
    case "toggle":
      return { ...state, selected: toggled(state.selected, event.id), anchor: event.id, active: event.id };
    case "focus":
      return state.active === event.id ? state : { ...state, active: event.id };
    case "menu":
      if (state.selected.has(event.id)) return { ...state, active: event.id };
      return { ...state, selected: new Set([event.id]), anchor: event.id, active: event.id };
    case "all":
      return { ...state, selected: new Set(order), anchor: state.anchor ?? order[0] ?? null };
    case "clear":
      return { ...state, selected: new Set(), anchor: null };
    case "order":
      return reorder(state, event.ids);
  }
}

export function selectedInOrder(state: ListSelectionState): string[] {
  return state.order.filter((id) => state.selected.has(id));
}
