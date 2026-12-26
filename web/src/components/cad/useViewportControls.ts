import { useCallback, type KeyboardEvent, type RefObject } from "react";
import { useCopy } from "../../core/copy";
import { menuGroups, useMenu, type MenuAction, type OpenMenu } from "../ui/Menu";
import { animateCameraTo, type FramedContext } from "./three/studio";
import { currentDirection, fittedPosition, presetPosition, type CameraPreset } from "./three/views";
import {
  displayItems, pointItems, viewCommands, viewItems, type CoordinateFormat, type DisplayToggle, type Point,
} from "./viewMenu";
import { centerOf, useViewportClicks, type ViewportPoint } from "./viewportClicks";
import { runViewportKey } from "./viewportKeys";

interface Options {
  mountRef: RefObject<HTMLElement | null>;
  ctxRef: RefObject<FramedContext | null>;
  enabled: boolean;
  onPreset: (preset: CameraPreset) => void;
  onReset?: () => void;
  toggles: DisplayToggle[];
  actions?: MenuAction[];
  surfaceAt: (point: ViewportPoint) => Point | null;
  coordinates: CoordinateFormat;
  pin?: (point: [number, number, number]) => void;
}

export function useViewportControls({
  mountRef, ctxRef, enabled, onPreset, onReset, toggles, actions = [], surfaceAt, coordinates, pin,
}: Options) {
  const menu = useMenu();
  const copy = useCopy();

  const look = useCallback((preset: CameraPreset) => {
    const ctx = ctxRef.current;
    if (!ctx) return;
    onPreset(preset);
    animateCameraTo(ctx, presetPosition(preset, ctx), ctx.center.clone());
  }, [ctxRef, onPreset]);

  const fit = () => {
    const ctx = ctxRef.current;
    if (ctx) animateCameraTo(ctx, fittedPosition(currentDirection(ctx), ctx), ctx.center.clone());
  };

  const reset = () => {
    onReset?.();
    look("iso");
  };

  const buildMenu = (at: ViewportPoint | null): OpenMenu => {
    const point = at && surfaceAt(at);
    return {
      label: "View",
      items: menuGroups(
        point ? pointItems({ point, format: coordinates, copy, pin }) : [],
        [...viewItems({ fit, look }), ...actions],
        displayItems(toggles),
        [{ id: "reset", label: "Reset view", onSelect: reset }],
      ),
    };
  };

  useViewportClicks(mountRef, {
    onMenu: (point) => menu.openAt(
      point ? { x: point.clientX, y: point.clientY } : centerOf(mountRef.current!),
      buildMenu(point),
    ),
  }, enabled);

  const onKeyDown = (event: KeyboardEvent) => runViewportKey(event, {
    ...viewCommands({ fit, look }),
    ...Object.fromEntries(toggles.map(({ id, onToggle }) => [id, onToggle])),
  });

  return { look, onKeyDown, viewMenu: () => buildMenu(null) };
}
