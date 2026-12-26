import { useEffect, useRef, type RefObject } from "react";

export const CLICK_TOLERANCE = 4;

export interface ViewportPoint {
  clientX: number;
  clientY: number;
}

interface Press extends ViewportPoint {
  pointerId: number;
  button: number;
  moved: boolean;
  menu: boolean;
}

type PointerInput = ViewportPoint & Pick<PointerEvent, "pointerId" | "button">;

export interface ClickHandlers<Event extends ViewportPoint = PointerEvent> {
  onClick?: (event: Event) => void;
  onMenu: (point: ViewportPoint | null) => void;
}

/**
 * Tells clicks from drags. Linux and macOS send `contextmenu` when the button goes down and Windows sends it after
 * release, so a menu opens only once both the event and an unmoved release have been seen.
 */
export function createClickTracker<Event extends PointerInput>({ onClick, onMenu }: ClickHandlers<Event>) {
  let press: Press | undefined;
  let released: Press | undefined;
  return {
    expectsMenu: () => Boolean(press ?? released),
    forget() {
      released = undefined;
    },
    down({ pointerId, button, clientX, clientY }: Event) {
      if (press && press.pointerId !== pointerId) press.moved = true;
      else press = { pointerId, button, clientX, clientY, moved: false, menu: false };
    },
    move({ clientX, clientY }: ViewportPoint) {
      if (press && Math.hypot(clientX - press.clientX, clientY - press.clientY) > CLICK_TOLERANCE) press.moved = true;
    },
    up(event: Event) {
      if (!press || press.pointerId !== event.pointerId) return;
      const ended = press;
      press = undefined;
      if (ended.menu) {
        if (!ended.moved) onMenu(ended);
      } else if (ended.button === 2) {
        released = ended;
      } else if (ended.button === 0 && !ended.moved) {
        onClick?.(event);
      }
    },
    cancel() {
      press = released = undefined;
    },
    menu() {
      if (press) {
        press.menu = true;
        return;
      }
      const click = released;
      released = undefined;
      if (!click?.moved) onMenu(click ?? null);
    },
  };
}

export function trackClicks(element: HTMLElement, handlers: ClickHandlers): () => void {
  const tracker = createClickTracker(handlers);
  const onContextMenu = (event: MouseEvent) => {
    const startedHere = tracker.expectsMenu();
    if (!startedHere && !element.contains(event.target as Node)) return;
    event.preventDefault();
    if (startedHere) event.stopPropagation();
    tracker.menu();
  };
  const { forget, down, move, up, cancel } = tracker;
  window.addEventListener("pointerdown", forget, true);
  window.addEventListener("keydown", forget, true);
  element.addEventListener("pointerdown", down);
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", cancel);
  window.addEventListener("contextmenu", onContextMenu, true);
  return () => {
    window.removeEventListener("pointerdown", forget, true);
    window.removeEventListener("keydown", forget, true);
    element.removeEventListener("pointerdown", down);
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("contextmenu", onContextMenu, true);
  };
}

export function useViewportClicks(ref: RefObject<HTMLElement | null>, handlers: ClickHandlers, active = true): void {
  const current = useRef(handlers);
  current.current = handlers;
  useEffect(() => {
    const element = ref.current;
    if (!element || !active) return;
    return trackClicks(element, {
      onClick: (event) => current.current.onClick?.(event),
      onMenu: (point) => current.current.onMenu(point),
    });
  }, [ref, active]);
}

export function centerOf(element: HTMLElement): { x: number; y: number } {
  const { left, top, width, height } = element.getBoundingClientRect();
  return { x: left + width / 2, y: top + height / 2 };
}
