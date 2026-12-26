import * as THREE from "three";
import { describe, expect, it, vi } from "vitest";
import type { MenuAction } from "../../core/menuModel";
import { comparisonPane, type ComparisonLayout } from "./three/comparison";
import { MODEL_VIEWS, SCENE_VIEWS, viewDirection, type CameraPreset } from "./three/views";
import { coordinateText, displayItems, pinPoint, pointItems, viewCommands, viewItems } from "./viewMenu";
import { createClickTracker } from "./viewportClicks";
import { COMMAND_KEYS, viewportCommand, type KeyPress } from "./viewportKeys";

const at = (clientX: number, clientY: number, button = 0, pointerId = 1) => ({ clientX, clientY, button, pointerId });

describe("click tracking", () => {
  function tracker() {
    const onClick = vi.fn();
    const onMenu = vi.fn();
    return { onClick, onMenu, ...createClickTracker({ onClick, onMenu }) };
  }

  it("opens the menu on release when the platform sends contextmenu on press", () => {
    const { onMenu, onClick, down, move, menu, up } = tracker();
    down(at(10, 10, 2));
    menu();
    expect(onMenu).not.toHaveBeenCalled();
    move(at(13, 12));
    up(at(13, 12, 2));
    expect(onMenu).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ clientX: 10, clientY: 10 }));
    expect(onClick).not.toHaveBeenCalled();
  });

  it("opens the menu once when contextmenu follows the release", () => {
    const { onMenu, down, up, menu, expectsMenu } = tracker();
    down(at(10, 10, 2));
    up(at(10, 10, 2));
    expect(onMenu).not.toHaveBeenCalled();
    expect(expectsMenu()).toBe(true);
    menu();
    expect(onMenu).toHaveBeenCalledTimes(1);
    expect(expectsMenu()).toBe(false);
  });

  it.each(["press", "release"])("stays quiet after a pan when contextmenu comes on %s", (order) => {
    const { onMenu, down, move, up, menu, expectsMenu } = tracker();
    down(at(10, 10, 2));
    if (order === "press") menu();
    move(at(60, 10));
    move(at(10, 10));
    up(at(10, 10, 2));
    if (order === "release") {
      expect(expectsMenu()).toBe(true);
      menu();
    }
    expect(onMenu).not.toHaveBeenCalled();
  });

  it("reports primary clicks and ignores orbits, other buttons and second fingers", () => {
    const { onClick, onMenu, down, move, up, cancel } = tracker();
    down(at(0, 0));
    up(at(3, 2));
    expect(onClick).toHaveBeenCalledTimes(1);
    down(at(0, 0));
    move(at(30, 0));
    up(at(30, 0));
    down(at(0, 0, 1));
    up(at(0, 0, 1));
    down(at(0, 0));
    down(at(40, 0, 0, 2));
    up(at(40, 0, 0, 2));
    up(at(0, 0));
    down(at(0, 0));
    cancel();
    up(at(0, 0));
    expect(onClick).toHaveBeenCalledTimes(1);
    down(at(0, 0));
    move(at(30, 0));
    down(at(0, 0));
    up(at(0, 0));
    expect(onClick).toHaveBeenCalledTimes(2);
    expect(onMenu).not.toHaveBeenCalled();
  });

  it("treats Control-click on macOS as a menu and a keyboard request as one without a point", () => {
    const { onClick, onMenu, down, menu, up } = tracker();
    down(at(5, 5));
    menu();
    up(at(5, 5));
    expect(onClick).not.toHaveBeenCalled();
    expect(onMenu).toHaveBeenLastCalledWith(expect.objectContaining({ clientX: 5 }));
    menu();
    expect(onMenu).toHaveBeenLastCalledWith(null);
  });
});

describe("viewport keys", () => {
  const press = (key: string, code: string, change: Partial<KeyPress> = {}) =>
    viewportCommand({ key, code, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...change });

  it("uses the Blender number keys and Ctrl for the opposite side", () => {
    expect(["1", "3", "7"].map((key) => press(key, `Digit${key}`))).toEqual(["front", "right", "top"]);
    expect(["1", "3", "7"].map((key) => press(key, `Numpad${key}`, { ctrlKey: true }))).toEqual(["back", "left", "bottom"]);
    expect(press("Home", "Numpad7")).toBe("top");
    expect(press("&", "Digit1")).toBe("front");
    expect(press("1", "Digit1", { metaKey: true })).toBeNull();
    expect(press("2", "Digit2")).toBeNull();
  });

  it("separates the three visibility keys and ignores browser shortcuts", () => {
    expect(press("h", "KeyH")).toBe("hide");
    expect(press("H", "KeyH", { shiftKey: true })).toBe("hideOthers");
    expect(press("˙", "KeyH", { altKey: true })).toBe("showAll");
    expect(press("h", "KeyH", { ctrlKey: true })).toBeNull();
    expect(press("f", "KeyF", { ctrlKey: true })).toBeNull();
    expect(press("r", "KeyR", { metaKey: true })).toBeNull();
  });

  it("maps letters by their label, and by position on other alphabets", () => {
    expect(["f", "F", "r", "z", "w", "g", "l"].map((key) => press(key, "Unidentified")))
      .toEqual(["focus", "focus", "iso", "wireframe", "wireframe", "grid", "legality"]);
    expect(press("я", "KeyZ")).toBe("wireframe");
    expect(press("z", "KeyY")).toBe("wireframe");
    expect(press("Home", "Home")).toBe("fit");
    expect(press("Escape", "Escape")).toBe("deselect");
  });
});

describe("view menu", () => {
  it("lists the same views, with working shortcuts, for every viewport", () => {
    const look = vi.fn();
    const fit = vi.fn();
    const items = viewItems({ fit, look });
    expect(items.map(({ label }) => label)).toEqual(["Fit all", "Front", "Back", "Left", "Right", "Top", "Bottom", "Isometric"]);
    items.forEach((item) => item.onSelect());
    expect(fit).toHaveBeenCalledTimes(1);
    expect(look.mock.calls.flat()).toEqual(["front", "back", "left", "right", "top", "bottom", "iso"]);
    const commands = viewCommands({ fit, look });
    for (const { id, hint } of items) {
      const key = hint!.split("+").at(-1)!;
      const code = /^\d$/.test(key) ? `Digit${key}` : `Key${key}`;
      const command = viewportCommand({ key, code, ctrlKey: hint!.startsWith("Ctrl"), metaKey: false, altKey: false, shiftKey: false });
      expect(command).toBe(id);
      expect(commands[command!]).toBeTypeOf("function");
    }
  });

  it("shows display options as checked items", () => {
    const onToggle = vi.fn();
    const [item] = displayItems([{ id: "grid", label: "Grid", checked: true, hint: COMMAND_KEYS.grid, onToggle }]);
    expect(item).toMatchObject({ id: "grid", label: "Grid", checked: true, hint: "G" });
    void item.onSelect();
    expect(onToggle).toHaveBeenCalled();
  });

  it("copies source coordinates and pins the displayed point", async () => {
    const point = [1234.56, -20, 0.04] as const;
    expect(coordinateText(point, { scale: 1, unit: "mm" })).toBe("1234.6, -20.0, 0.0 mm");
    expect(coordinateText(point, { scale: 1000, unit: "file units" })).toBe("1.2346, -0.0200, 0.0000 file units");
    const copy = vi.fn(async () => undefined);
    const pin = vi.fn();
    const run = (items: MenuAction[], id: string) => items.find((item) => item.id === id)?.onSelect();
    const items = pointItems({ point, format: { scale: 1, unit: "mm" }, copy, pin });
    await run(items, "copy-coordinates");
    expect(copy).toHaveBeenCalledWith("1234.6, -20.0, 0.0 mm", "coordinates");
    await run(items, "add-pin");
    expect(pin).toHaveBeenCalledWith(pinPoint(point));
    expect(pinPoint(point)).toEqual([1234.6, -20, 0]);
    expect(pointItems({ point, format: { scale: 1, unit: "mm" }, copy }).map(({ label }) => label)).toEqual(["Copy coordinates"]);
  });
});

describe("view directions", () => {
  it.each([
    ["models", MODEL_VIEWS, [0, 0, 1]], ["Z-up scenes", SCENE_VIEWS.z, [0, 0, 1]], ["Y-up scenes", SCENE_VIEWS.y, [0, 1, 0]],
  ] as const)("keeps opposite sides and the right side consistent for %s", (_, views, up) => {
    const look = (preset: CameraPreset) => viewDirection(views, preset);
    for (const [side, opposite] of [["front", "back"], ["left", "right"], ["top", "bottom"]] as const) {
      expect(look(side).dot(look(opposite))).toBeCloseTo(-1, 6);
    }
    expect(look("top").dot(new THREE.Vector3(...up))).toBeCloseTo(1, 6);
    const right = new THREE.Vector3(...up).cross(look("front"));
    expect(right.distanceTo(look("right"))).toBeLessThan(1e-9);
  });
});

describe("comparison pane under the pointer", () => {
  const rect = { left: 100, top: 20, width: 801, height: 400 };
  const pane = (x: number, change: Partial<ComparisonLayout>) =>
    comparisonPane(x, rect, { mode: "side", hasBase: true, hasHead: true, swipe: 0.25, onion: 0.5, ...change });

  it("splits the canvas only in side by side mode", () => {
    expect(pane(499, {})).toEqual({ model: "base", rect: { left: 100, top: 20, width: 400, height: 400 } });
    expect(pane(500, {})).toEqual({ model: "head", rect: { left: 500, top: 20, width: 401, height: 400 } });
    expect(pane(300, { mode: "swipe" })).toEqual({ model: "base", rect });
    expect(pane(301, { mode: "swipe" })).toEqual({ model: "head", rect });
  });

  it("picks the more visible model and the only model", () => {
    expect(pane(300, { mode: "onion", onion: 0.2 }).model).toBe("base");
    expect(pane(300, { mode: "onion", onion: 0.8 }).model).toBe("head");
    expect(pane(300, { mode: "diff" }).model).toBe("head");
    expect(pane(300, { hasHead: false })).toEqual({ model: "base", rect });
    expect(pane(300, { hasBase: false })).toEqual({ model: "head", rect });
  });
});
