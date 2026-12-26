import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { focusOrigin, pushLayer, returnFocus, type FocusOrigin } from "../../core/layers";
import {
  isMenuAction,
  placeMenu,
  stepIndex,
  typeAheadIndex,
  type Box,
  type MenuAction,
  type OpenMenu,
} from "../../core/menuModel";
import { isTypingTarget } from "../../core/shortcuts";
import { Icon } from "./Icon";
import { useNotice } from "./Notice";

export { menuGroups } from "../../core/menuModel";
export type { MenuAction, MenuGroup, MenuItem, OpenMenu } from "../../core/menuModel";

interface MenuApi {
  openAt(point: { x: number; y: number }, menu: OpenMenu): void;
  openFrom(element: HTMLElement, menu: OpenMenu): void;
  contextMenuHandler(build: () => OpenMenu): (event: MouseEvent) => void;
}

interface MenuRequest {
  menu: OpenMenu;
  anchor: Box;
  focusFirst: boolean;
  trigger?: HTMLElement;
  onClose?: () => void;
}

interface ActiveMenu extends MenuRequest {
  id: number;
  origin: FocusOrigin | null;
}

interface MenuContextValue extends MenuApi {
  toggleFrom(trigger: HTMLElement, menu: OpenMenu, onClose: () => void): boolean;
}

const TYPE_AHEAD_MS = 600;
const MenuContext = createContext<MenuContextValue | null>(null);

function boxOf(element: HTMLElement): Box {
  const { left, top, right, bottom } = element.getBoundingClientRect();
  return { left, top, right, bottom };
}

function selectedTextIn(element: Element): string {
  const selection = window.getSelection();
  if (!selection || selection.isCollapsed || !selection.containsNode(element, true)) return "";
  return selection.toString().trim();
}

function openedByKeyboard(event: MouseEvent): boolean {
  const { pointerType } = event.nativeEvent as PointerEvent;
  return event.button !== 2 && !event.ctrlKey && pointerType !== "touch" && pointerType !== "pen" && event.detail === 0;
}

function MenuSurface({ active, onClose, onSelect }: {
  active: ActiveMenu;
  onClose: (restore?: boolean) => void;
  onSelect: (action: MenuAction) => void;
}) {
  const { menu, anchor, focusFirst, trigger } = active;
  const surface = useRef<HTMLDivElement>(null);
  const typed = useRef({ text: "", at: 0 });
  const actions = menu.items.filter(isMenuAction);
  const checkable = actions.some(({ checked }) => checked !== undefined);

  const rows = () => [...surface.current!.querySelectorAll<HTMLElement>("[data-menu-item]")];
  const focusAt = (index: number | null) => {
    if (index !== null) rows()[index]?.focus();
  };

  useLayoutEffect(() => {
    const element = surface.current!;
    const { clientWidth, clientHeight } = document.documentElement;
    const size = { width: element.offsetWidth, height: element.offsetHeight };
    const { left, top } = placeMenu(anchor, size, { width: clientWidth, height: clientHeight });
    element.style.left = `${left}px`;
    element.style.top = `${top}px`;
    const first = focusFirst ? element.querySelector<HTMLElement>("[data-menu-item]") : null;
    (first ?? element).focus({ preventScroll: true });
  }, [anchor, focusFirst]);

  useEffect(() => {
    const removeLayer = pushLayer({ kind: "menu", element: () => surface.current, onEscape: () => onClose() });
    const outside = (event: Event) => {
      const target = event.target instanceof Node ? event.target : null;
      if (target && surface.current?.contains(target)) return;
      if (event.type === "pointerdown" && (event as PointerEvent).button === 0 && trigger?.contains(target)) return;
      onClose();
    };
    const leave = () => onClose();
    const frame = requestAnimationFrame(() => window.addEventListener("scroll", outside, true));
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("blur", leave);
    window.addEventListener("resize", leave);
    window.addEventListener("popstate", leave);
    return () => {
      removeLayer();
      cancelAnimationFrame(frame);
      window.removeEventListener("scroll", outside, true);
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("blur", leave);
      window.removeEventListener("resize", leave);
      window.removeEventListener("popstate", leave);
    };
  }, [onClose, trigger]);

  const onKeyDown = (event: KeyboardEvent) => {
    const items = rows();
    const current = items.indexOf(document.activeElement as HTMLElement);
    const step = stepIndex(event.key, current, items.length);
    const typing = typed.current.text !== "" && event.timeStamp - typed.current.at < TYPE_AHEAD_MS;
    if (step !== null) {
      focusAt(step);
    } else if (event.key === "Tab") {
      onClose();
    } else if (event.key === "Enter" || (event.key === " " && !typing)) {
      if (!event.repeat && current >= 0) onSelect(actions[current]);
    } else if (event.key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) {
      typed.current = { text: (typing ? typed.current.text : "") + event.key, at: event.timeStamp };
      focusAt(typeAheadIndex(actions.map(({ label }) => label), typed.current.text, current));
    } else {
      return;
    }
    event.preventDefault();
  };

  return createPortal(
    <div
      ref={surface}
      className={`menu${checkable ? " menu-checkable" : ""}`}
      role="menu"
      aria-label={menu.label}
      tabIndex={-1}
      onKeyDown={onKeyDown}
      onContextMenu={(event) => event.preventDefault()}
      onBlur={(event) => {
        const next = event.relatedTarget;
        if (next && !event.currentTarget.contains(next) && !trigger?.contains(next)) onClose(false);
      }}
    >
      {menu.items.map((item, index) => {
        if ("separator" in item) return <div key={`separator-${index}`} className="menu-separator" role="separator" />;
        if ("heading" in item) {
          return <div key={`heading-${index}`} className="menu-heading" role="presentation">{item.heading}</div>;
        }
        const reason = item.disabled || undefined;
        return (
          <div
            key={item.id}
            className={`menu-item${item.danger ? " menu-item-danger" : ""}`}
            role={item.checked === undefined ? "menuitem" : "menuitemcheckbox"}
            aria-checked={item.checked}
            aria-disabled={reason ? true : undefined}
            aria-description={reason}
            aria-keyshortcuts={item.hint}
            aria-label={item.label}
            title={reason}
            tabIndex={-1}
            data-menu-item={item.id}
            onPointerMove={(event) => {
              if (event.pointerType === "mouse") event.currentTarget.focus({ preventScroll: true });
            }}
            onClick={() => onSelect(item)}
          >
            {checkable && <span className="menu-check">{item.checked && <Icon name="check" size={12} />}</span>}
            <span className="menu-label">{item.label}</span>
            {item.hint && <span className="menu-hint">{item.hint}</span>}
            {reason && <span className="menu-reason">{reason}</span>}
          </div>
        );
      })}
    </div>,
    document.body,
  );
}

export function MenuProvider({ children }: { children: ReactNode }) {
  const notify = useNotice();
  const [active, setActive] = useState<ActiveMenu | null>(null);
  const current = useRef<ActiveMenu | null>(null);
  const lastId = useRef(0);
  const textAtPress = useRef("");

  const close = useCallback((restore = true) => {
    const closing = current.current;
    if (!closing) return;
    current.current = null;
    setActive(null);
    if (restore) returnFocus(closing.origin, document.querySelector<HTMLElement>(".menu"));
    closing.onClose?.();
  }, []);

  const show = useCallback((request: MenuRequest, fallback: HTMLElement | null) => {
    if (!request.menu.items.some(isMenuAction)) return false;
    const replaced = current.current;
    const origin = replaced ? replaced.origin : focusOrigin(fallback);
    lastId.current += 1;
    current.current = { ...request, id: lastId.current, origin };
    setActive(current.current);
    replaced?.onClose?.();
    return true;
  }, []);

  const select = useCallback((action: MenuAction) => {
    if (action.disabled) return;
    close();
    const report = (error: unknown) => {
      notify(error instanceof Error ? error.message : String(error), { tone: "error" });
    };
    try {
      Promise.resolve(action.onSelect()).catch(report);
    } catch (error) {
      report(error);
    }
  }, [close, notify]);

  useEffect(() => {
    const remember = () => {
      textAtPress.current = window.getSelection()?.toString().trim() ?? "";
    };
    window.addEventListener("pointerdown", remember, true);
    return () => window.removeEventListener("pointerdown", remember, true);
  }, []);

  const value = useMemo<MenuContextValue>(() => ({
    openAt: ({ x, y }, menu) => {
      show({ menu, anchor: { left: x, top: y, right: x, bottom: y }, focusFirst: false }, null);
    },
    openFrom: (element, menu) => {
      show({ menu, anchor: boxOf(element), focusFirst: true }, element);
    },
    toggleFrom: (trigger, menu, onClose) => {
      if (current.current?.trigger === trigger) {
        close();
        return false;
      }
      return show({ menu, anchor: boxOf(trigger), focusFirst: true, trigger, onClose }, trigger);
    },
    contextMenuHandler: (build) => (event) => {
      const element = event.currentTarget as HTMLElement;
      const keyboard = openedByKeyboard(event);
      if (event.defaultPrevented || (event.shiftKey && !keyboard) || isTypingTarget(event.target)) return;
      if (!element.contains(event.target as Node)) return;
      const text = selectedTextIn(element);
      if (text && (keyboard || text === textAtPress.current)) return;
      const { clientX: x, clientY: y } = event;
      const anchor = keyboard ? boxOf(element) : { left: x, top: y, right: x, bottom: y };
      if (!show({ menu: build(), anchor, focusFirst: keyboard }, element)) return;
      event.preventDefault();
      if (text) window.getSelection()?.removeAllRanges();
    },
  }), [show, close]);

  return (
    <MenuContext.Provider value={value}>
      {children}
      {active && <MenuSurface key={active.id} active={active} onClose={close} onSelect={select} />}
    </MenuContext.Provider>
  );
}

function useMenuContext(): MenuContextValue {
  const context = useContext(MenuContext);
  if (!context) throw new Error("MenuProvider is missing.");
  return context;
}

export function useMenu(): MenuApi {
  return useMenuContext();
}

export function MenuButton({ label, build, disabled }: {
  label: string;
  build: () => OpenMenu;
  disabled?: boolean;
}) {
  const { toggleFrom } = useMenuContext();
  const [expanded, setExpanded] = useState(false);
  return (
    <button
      ref={(button) => {
        if (button?.closest("[data-row-id]")) button.tabIndex = -1;
      }}
      type="button"
      className="menu-button"
      aria-label={label}
      aria-haspopup="menu"
      aria-expanded={expanded}
      disabled={disabled}
      onClick={(event) => {
        event.stopPropagation();
        setExpanded(toggleFrom(event.currentTarget, build(), () => setExpanded(false)));
      }}
    >
      <Icon name="more" size={16} />
    </button>
  );
}
