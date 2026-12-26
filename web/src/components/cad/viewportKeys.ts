import { isTypingTarget } from "../../core/shortcuts";
import type { CameraPreset } from "./three/views";

export type ViewportCommand =
  | CameraPreset
  | "fit"
  | "focus"
  | "wireframe"
  | "grid"
  | "legality"
  | "hide"
  | "hideOthers"
  | "showAll"
  | "deselect";

export type ViewportCommands = Partial<Record<ViewportCommand, () => void>>;

export interface KeyPress {
  key: string;
  code: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

export const COMMAND_KEYS: Record<ViewportCommand, string> = {
  fit: "Home",
  focus: "F",
  front: "1",
  back: "Ctrl+1",
  right: "3",
  left: "Ctrl+3",
  top: "7",
  bottom: "Ctrl+7",
  iso: "R",
  wireframe: "Z",
  grid: "G",
  legality: "L",
  hide: "H",
  hideOthers: "Shift+H",
  showAll: "Alt+H",
  deselect: "Esc",
};

const FACING: Record<string, [CameraPreset, CameraPreset]> = {
  1: ["front", "back"],
  3: ["right", "left"],
  7: ["top", "bottom"],
};

const LETTERS: Record<string, ViewportCommand> = {
  f: "focus",
  r: "iso",
  z: "wireframe",
  w: "wireframe",
  g: "grid",
  l: "legality",
};

export function viewportCommand({ key, code, ctrlKey, metaKey, altKey, shiftKey }: KeyPress): ViewportCommand | null {
  if (metaKey) return null;
  const digit = /^(?:Digit|Numpad)(\d)$/.exec(code)?.[1];
  if (digit) {
    if (altKey || shiftKey) return null;
    return FACING[digit]?.[ctrlKey ? 1 : 0] ?? null;
  }
  if (ctrlKey) return null;
  const letter = /^[a-z]$/i.test(key) ? key.toLowerCase() : /^Key([A-Z])$/.exec(code)?.[1].toLowerCase();
  if (letter === "h") {
    if (altKey) return shiftKey ? null : "showAll";
    return shiftKey ? "hideOthers" : "hide";
  }
  if (altKey || shiftKey) return null;
  if (key === "Home") return "fit";
  if (key === "Escape") return "deselect";
  return letter ? LETTERS[letter] ?? null : null;
}

export function runViewportKey(
  event: KeyPress & { target: EventTarget; defaultPrevented: boolean; preventDefault: () => void },
  commands: ViewportCommands,
): void {
  if (event.defaultPrevented || isTypingTarget(event.target)) return;
  const command = viewportCommand(event);
  const run = command && commands[command];
  if (!run) return;
  event.preventDefault();
  run();
}
