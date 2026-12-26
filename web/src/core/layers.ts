export interface Layer {
  kind: "dialog" | "menu";
  element: () => HTMLElement | null;
  onEscape: () => void;
}

const FOCUSABLE = [
  "a[href]",
  "button:not(:disabled)",
  "input:not(:disabled):not([type=hidden])",
  "select:not(:disabled)",
  "textarea:not(:disabled)",
  "summary",
  "[contenteditable=true]",
  "[tabindex]",
].join(",");

const layers: Layer[] = [];

export function hasOpenLayer(): boolean {
  return layers.length > 0;
}

export function closeOpenMenu(): void {
  const top = layers.at(-1);
  if (top?.kind === "menu") top.onEscape();
}

export function wrapFocusIndex(current: number, count: number, backwards: boolean): number | null {
  if (count === 0) return null;
  if (current < 0) return backwards ? count - 1 : 0;
  if (backwards && current === 0) return count - 1;
  if (!backwards && current === count - 1) return 0;
  return null;
}

function keepFocusInside(event: KeyboardEvent, container: HTMLElement): void {
  const stops = [...container.querySelectorAll<HTMLElement>(FOCUSABLE)]
    .filter((element) => element.tabIndex >= 0 && element.getClientRects().length > 0);
  const active = document.activeElement;
  if (stops.length === 0) {
    event.preventDefault();
    container.focus({ preventScroll: true });
    return;
  }
  if (active !== container && container.contains(active) && !stops.includes(active as HTMLElement)) return;
  const target = wrapFocusIndex(stops.indexOf(active as HTMLElement), stops.length, event.shiftKey);
  if (target === null) return;
  event.preventDefault();
  stops[target].focus();
}

function onKeyDown(event: KeyboardEvent): void {
  const top = layers.at(-1);
  if (!top || event.defaultPrevented || event.isComposing) return;
  if (event.key === "Escape") {
    event.preventDefault();
    top.onEscape();
  } else if (event.key === "Tab" && top.kind === "dialog") {
    const container = top.element();
    if (container) keepFocusInside(event, container);
  }
}

export function pushLayer(layer: Layer): () => void {
  if (layers.length === 0) window.addEventListener("keydown", onKeyDown);
  layers.push(layer);
  return () => {
    const index = layers.indexOf(layer);
    if (index < 0) return;
    layers.splice(index, 1);
    if (layers.length === 0) window.removeEventListener("keydown", onKeyDown);
  };
}

export interface FocusOrigin {
  element: HTMLElement;
  list: HTMLElement | null;
}

export function focusOrigin(fallback: HTMLElement | null = null): FocusOrigin | null {
  const active = document.activeElement;
  const element = active instanceof HTMLElement && active !== document.body ? active : fallback;
  if (!element) return null;
  return { element, list: element.closest<HTMLElement>("[data-row-id]")?.parentElement ?? null };
}

export function returnFocus(origin: FocusOrigin | null, leaving: HTMLElement | null): void {
  const active = document.activeElement;
  if (active && active !== document.body && !leaving?.contains(active)) return;
  const target = origin?.element.isConnected
    ? origin.element
    : origin?.list?.querySelector<HTMLElement>('[data-row-id][tabindex="0"]');
  target?.focus({ preventScroll: true });
}
