import type { MenuAction } from "../../core/menuModel";
import type { CameraPreset } from "./three/views";
import { COMMAND_KEYS, type ViewportCommands } from "./viewportKeys";

const VIEWS: { id: CameraPreset; label: string }[] = [
  { id: "front", label: "Front" },
  { id: "back", label: "Back" },
  { id: "left", label: "Left" },
  { id: "right", label: "Right" },
  { id: "top", label: "Top" },
  { id: "bottom", label: "Bottom" },
  { id: "iso", label: "Isometric" },
];

export interface DisplayToggle {
  id: string;
  label: string;
  checked: boolean;
  hint?: string;
  onToggle: () => void;
}

export interface ViewActions {
  fit: () => void;
  look: (preset: CameraPreset) => void;
}

export function viewCommands({ fit, look }: ViewActions): ViewportCommands {
  return { fit, focus: fit, ...Object.fromEntries(VIEWS.map(({ id }) => [id, () => look(id)])) };
}

export function viewItems({ fit, look }: ViewActions): MenuAction[] {
  return [
    { id: "fit", label: "Fit all", hint: COMMAND_KEYS.fit, onSelect: fit },
    ...VIEWS.map(({ id, label }) => ({ id, label, hint: COMMAND_KEYS[id], onSelect: () => look(id) })),
  ];
}

export function displayItems(toggles: DisplayToggle[]): MenuAction[] {
  return toggles.map(({ onToggle, ...toggle }) => ({ ...toggle, onSelect: onToggle }));
}

export interface CoordinateFormat {
  scale: number;
  unit: string;
}

export type Point = readonly [number, number, number];

export function coordinateValues([x, y, z]: Point, { scale }: CoordinateFormat): string[] {
  return [x, y, z].map((value) => (value / scale).toFixed(scale > 1 ? 4 : 1));
}

export function coordinateText(point: Point, format: CoordinateFormat): string {
  return `${coordinateValues(point, format).join(", ")} ${format.unit}`;
}

export function pointItems({ point, format, copy, pin }: {
  point: Point;
  format: CoordinateFormat;
  copy: (text: string, what: string) => Promise<void>;
  pin?: (point: [number, number, number]) => void;
}): MenuAction[] {
  const items: MenuAction[] = [
    { id: "copy-coordinates", label: "Copy coordinates", onSelect: () => copy(coordinateText(point, format), "coordinates") },
  ];
  if (pin) items.push({ id: "add-pin", label: "Add pin", onSelect: () => pin(pinPoint(point)) });
  return items;
}

export function pinPoint(point: Point): [number, number, number] {
  return point.map((value) => Number(value.toFixed(1))) as [number, number, number];
}
