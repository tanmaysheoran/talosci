import { createContext, useCallback, useContext, useEffect, useReducer, useRef, useState, type ReactNode } from "react";

export interface NoticeOptions {
  tone?: "info" | "error";
  action?: { label: string; onSelect: () => void };
}

export type Notify = (message: string, options?: NoticeOptions) => void;

export interface NoticeEntry {
  id: number;
  message: string;
  action?: NoticeOptions["action"];
}

export interface NoticeState {
  info: NoticeEntry | null;
  error: NoticeEntry | null;
}

export type NoticeEvent =
  | { type: "show"; tone: "info" | "error"; entry: NoticeEntry }
  | { type: "dismiss"; id: number };

const INFO_MS = 4000;
const NoticeContext = createContext<Notify | null>(null);

export function noticeReducer(state: NoticeState, event: NoticeEvent): NoticeState {
  if (event.type === "show") {
    return event.tone === "error"
      ? { info: null, error: event.entry }
      : { ...state, info: event.entry };
  }
  if (state.info?.id === event.id) return { ...state, info: null };
  if (state.error?.id === event.id) return { ...state, error: null };
  return state;
}

function NoticeLine({ entry, error, onDismiss }: {
  entry: NoticeEntry;
  error: boolean;
  onDismiss: (id: number) => void;
}) {
  const [held, setHeld] = useState(false);
  const { id, message, action } = entry;

  useEffect(() => {
    if (error || held) return;
    const timer = window.setTimeout(() => onDismiss(id), INFO_MS);
    return () => window.clearTimeout(timer);
  }, [error, held, id, onDismiss]);

  return (
    <div
      className={`notice${error ? " notice-error" : ""}`}
      role={error ? "alert" : "status"}
      onPointerEnter={() => setHeld(true)}
      onPointerLeave={() => setHeld(false)}
      onFocus={() => setHeld(true)}
      onBlur={() => setHeld(false)}
    >
      <span className="notice-message">{message}</span>
      {action && (
        <button
          type="button"
          className="notice-action"
          onClick={() => {
            onDismiss(id);
            action.onSelect();
          }}
        >
          {action.label}
        </button>
      )}
      {error && (
        <button type="button" className="notice-dismiss" aria-label="Dismiss" onClick={() => onDismiss(id)}>
          ×
        </button>
      )}
    </div>
  );
}

export function NoticeProvider({ children }: { children: ReactNode }) {
  const [state, dispatch] = useReducer(noticeReducer, { info: null, error: null });
  const nextId = useRef(0);

  const notify = useCallback<Notify>((message, options) => {
    nextId.current += 1;
    dispatch({
      type: "show",
      tone: options?.tone ?? "info",
      entry: { id: nextId.current, message, action: options?.action },
    });
  }, []);
  const dismiss = useCallback((id: number) => dispatch({ type: "dismiss", id }), []);
  const visible = state.info ?? state.error;

  return (
    <NoticeContext.Provider value={notify}>
      {children}
      <div className="notice-region" aria-live="polite">
        {visible && (
          <NoticeLine
            key={visible.id}
            entry={visible}
            error={visible === state.error}
            onDismiss={dismiss}
          />
        )}
      </div>
    </NoticeContext.Provider>
  );
}

export function useNotice(): Notify {
  const notify = useContext(NoticeContext);
  if (!notify) throw new Error("NoticeProvider is missing.");
  return notify;
}
