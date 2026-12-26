import { useEffect, useRef, useSyncExternalStore } from "react";
import { closeOpenMenu, hasOpenLayer } from "./layers";

export interface KeyStep {
  key: string;
  mod: boolean;
  shift: boolean;
  alt: boolean;
}

export type KeyPress = Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "shiftKey" | "altKey">;

interface Registration {
  combo: string;
  description: string;
  steps: KeyStep[];
  run: (event: KeyboardEvent) => void;
}

export interface PendingSequence {
  step: KeyStep;
  at: number;
}

const SEQUENCE_MS = 1000;
const MODIFIER_KEYS = new Set(["Shift", "Control", "Alt", "AltGraph", "Meta"]);
const NON_TEXT_INPUTS = new Set(["button", "checkbox", "color", "file", "image", "radio", "range", "reset", "submit"]);
const KEY_ALIASES: Record<string, string> = { esc: "escape", del: "delete", space: " ", plus: "+" };
const KEY_LABELS: Record<string, string> = {
  arrowdown: "↓",
  arrowleft: "←",
  arrowright: "→",
  arrowup: "↑",
  contextmenu: "Menu",
  escape: "Esc",
  " ": "Space",
};

const registry: Registration[] = [];
const subscribers = new Set<() => void>();
let listed: { combo: string; description: string }[] = [];
let pending: PendingSequence | null = null;

export function isMac(): boolean {
  return typeof navigator !== "undefined" && /mac|iphone|ipad/i.test(navigator.platform);
}

export function parseCombo(combo: string): KeyStep[] {
  return combo.trim().split(/\s+/).map((part) => {
    const names = part.toLowerCase().split("+");
    const key = names.pop() ?? "";
    return {
      key: KEY_ALIASES[key] ?? key,
      mod: names.includes("mod"),
      shift: names.includes("shift"),
      alt: names.includes("alt"),
    };
  });
}

export function comboLabel(combo: string, mac = isMac()): string {
  return parseCombo(combo).map((step) => {
    const key = KEY_LABELS[step.key] ?? step.key.charAt(0).toUpperCase() + step.key.slice(1);
    const names = [
      step.mod && (mac ? "⌘" : "Ctrl"),
      step.alt && (mac ? "⌥" : "Alt"),
      step.shift && (mac ? "⇧" : "Shift"),
      key,
    ].filter(Boolean);
    return names.join(mac ? "" : "+");
  }).join(" ");
}

export function matchesStep(step: KeyStep, press: KeyPress, mac: boolean): boolean {
  const key = press.key.toLowerCase();
  if (key !== step.key || press.altKey !== step.alt) return false;
  if ((mac ? press.metaKey : press.ctrlKey) !== step.mod) return false;
  if (mac ? press.ctrlKey : press.metaKey) return false;
  const shiftMadeTheSymbol = key.length === 1 && key === key.toUpperCase();
  return press.shiftKey === step.shift || (press.shiftKey && shiftMadeTheSymbol);
}

function sameStep(a: KeyStep, b: KeyStep): boolean {
  return a.key === b.key && a.mod === b.mod && a.shift === b.shift && a.alt === b.alt;
}

export function resolvePress(
  entries: readonly KeyStep[][],
  press: KeyPress,
  waiting: PendingSequence | null,
  now: number,
  mac: boolean,
): { match: number | null; pending: PendingSequence | null } {
  const last = (accepts: (steps: KeyStep[]) => boolean) =>
    entries.reduce<number | null>((found, steps, index) => (accepts(steps) ? index : found), null);
  if (waiting && now - waiting.at <= SEQUENCE_MS) {
    const match = last((steps) => steps.length === 2
      && sameStep(steps[0], waiting.step)
      && matchesStep(steps[1], press, mac));
    if (match !== null) return { match, pending: null };
  }
  const prefix = last((steps) => steps.length === 2 && matchesStep(steps[0], press, mac));
  if (prefix !== null) return { match: null, pending: { step: entries[prefix][0], at: now } };
  return { match: last((steps) => steps.length === 1 && matchesStep(steps[0], press, mac)), pending: null };
}

export function isTypingTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target instanceof HTMLInputElement) return !NON_TEXT_INPUTS.has(target.type);
  return target.isContentEditable || target.closest("textarea, select, .cm-editor") !== null;
}

function onKeyDown(event: KeyboardEvent): void {
  if (!event.key || event.defaultPrevented || event.isComposing || event.repeat) return;
  if (MODIFIER_KEYS.has(event.key)) return;
  const blocked = isTypingTarget(event.target)
    || hasOpenLayer()
    || document.querySelector("dialog[open]") !== null;
  const available = blocked
    ? registry.filter(({ steps }) => steps.every((step) => step.mod))
    : registry;
  const result = resolvePress(available.map(({ steps }) => steps), event, pending, event.timeStamp, isMac());
  pending = result.pending;
  if (result.match === null) return;
  event.preventDefault();
  closeOpenMenu();
  available[result.match].run(event);
}

function publish(): void {
  const byCombo = new Map(registry.map(({ combo, description }) => [combo, { combo, description }]));
  listed = [...byCombo.values()];
  subscribers.forEach((notify) => notify());
}

function register(entry: Registration): () => void {
  if (registry.length === 0) window.addEventListener("keydown", onKeyDown);
  registry.push(entry);
  publish();
  return () => {
    registry.splice(registry.indexOf(entry), 1);
    if (registry.length === 0) window.removeEventListener("keydown", onKeyDown);
    publish();
  };
}

export function useShortcut(
  combo: string,
  description: string,
  handler: (event: KeyboardEvent) => void,
  enabled = true,
): void {
  const latest = useRef(handler);
  useEffect(() => {
    latest.current = handler;
  });
  useEffect(() => {
    if (!enabled) return;
    return register({ combo, description, steps: parseCombo(combo), run: (event) => latest.current(event) });
  }, [combo, description, enabled]);
}

function subscribe(notify: () => void): () => void {
  subscribers.add(notify);
  return () => subscribers.delete(notify);
}

export function useShortcutList(): { combo: string; description: string }[] {
  return useSyncExternalStore(subscribe, () => listed, () => listed);
}
