import { useSyncExternalStore } from "react";
import { TIME_VIEWS, localOffset, type TimeView } from "./timestamps";

const VIEW_KEY = "talosci-time-view";
const SHARE_KEY = "talosci-share-offset";
const listeners = new Set<() => void>();
const session = new Map<string, string>();

function read(key: string): string | null {
  try {
    return window.localStorage.getItem(key) ?? session.get(key) ?? null;
  } catch {
    return session.get(key) ?? null;
  }
}

function write(key: string, value: string): void {
  session.set(key, value);
  try {
    window.localStorage.setItem(key, value);
  } catch {
  }
  listeners.forEach((notify) => notify());
}

function subscribe(notify: () => void): () => void {
  listeners.add(notify);
  window.addEventListener("storage", notify);
  return () => {
    listeners.delete(notify);
    window.removeEventListener("storage", notify);
  };
}

export function timeView(): TimeView {
  const saved = read(VIEW_KEY);
  return TIME_VIEWS.find((view) => view.id === saved)?.id ?? "local";
}

export function setTimeView(view: TimeView): void {
  write(VIEW_KEY, view);
}

export function sharesOffset(): boolean {
  return read(SHARE_KEY) !== "false";
}

export function setSharesOffset(share: boolean): void {
  write(SHARE_KEY, String(share));
}

/** Headers for a write, carrying this browser's UTC offset unless the author switched it off. */
export function offsetHeaders(): Record<string, string> {
  return sharesOffset() ? { "X-Talos-UTC-Offset": String(localOffset()) } : {};
}

export const useTimeView = () => useSyncExternalStore(subscribe, timeView, () => "local" as const);
export const useSharesOffset = () => useSyncExternalStore(subscribe, sharesOffset, () => true);
