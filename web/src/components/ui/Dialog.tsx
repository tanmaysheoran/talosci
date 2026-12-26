import React, {
  createContext,
  useCallback,
  useContext,
  useInsertionEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { focusOrigin, pushLayer, returnFocus, type FocusOrigin } from "../../core/layers";

export interface DialogProps {
  open: boolean;
  title: string;
  description?: string;
  onClose: () => void;
  children: React.ReactNode;
  footer?: React.ReactNode;
  wide?: boolean;
}

export const Dialog: React.FC<DialogProps> = ({
  open,
  title,
  description,
  onClose,
  children,
  footer,
  wide,
}) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const openerRef = useRef<FocusOrigin | null>(null);
  const onCloseRef = useRef(onClose);

  useInsertionEffect(() => {
    onCloseRef.current = onClose;
  });

  useInsertionEffect(() => {
    if (open) openerRef.current = focusOrigin();
  }, [open]);

  useLayoutEffect(() => {
    if (!open) return;
    const container = containerRef.current;
    const opener = openerRef.current;
    if (container && !container.contains(document.activeElement)) container.focus({ preventScroll: true });
    const removeLayer = pushLayer({
      kind: "dialog",
      element: () => containerRef.current,
      onEscape: () => onCloseRef.current(),
    });
    return () => {
      removeLayer();
      queueMicrotask(() => {
        if (!container?.isConnected) returnFocus(opener, container);
      });
    };
  }, [open]);

  if (!open) return null;

  return (
    <div
      className="modal-backdrop"
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={containerRef}
        className={`modal-dialog${wide ? " modal-dialog-wide" : ""}`}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        tabIndex={-1}
      >
        <div className="modal-header">
          <div>
            <h2 className="modal-title">{title}</h2>
            {description && <p className="modal-description">{description}</p>}
          </div>
          <button type="button" className="btn btn-sm" onClick={onClose} aria-label="Close dialog">
            ×
          </button>
        </div>
        <div className="modal-body">{children}</div>
        {footer && <div className="modal-footer">{footer}</div>}
      </div>
    </div>
  );
};

export interface ConfirmOptions {
  title: string;
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
}

type ConfirmFn = (options: ConfirmOptions) => Promise<boolean>;

const ConfirmContext = createContext<ConfirmFn | null>(null);

export const ConfirmProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [pending, setPending] = useState<{
    options: ConfirmOptions;
    resolve: (value: boolean) => void;
  } | null>(null);

  const confirm = useCallback<ConfirmFn>((options) => {
    return new Promise<boolean>((resolve) => {
      setPending({ options, resolve });
    });
  }, []);

  const settle = useCallback((accepted: boolean) => {
    setPending((current) => {
      current?.resolve(accepted);
      return null;
    });
  }, []);

  return (
    <ConfirmContext.Provider value={confirm}>
      {children}
      <Dialog
        open={pending !== null}
        title={pending?.options.title ?? "Confirm"}
        onClose={() => settle(false)}
        footer={
          <>
            <button
              type="button"
              className="btn"
              autoFocus={pending?.options.danger}
              onClick={() => settle(false)}
            >
              {pending?.options.cancelLabel ?? "Cancel"}
            </button>
            <button
              type="button"
              className={`btn ${pending?.options.danger ? "btn-danger" : "btn-primary"}`}
              autoFocus={!pending?.options.danger}
              onClick={() => settle(true)}
            >
              {pending?.options.confirmLabel ?? "Confirm"}
            </button>
          </>
        }
      >
        <p>{pending?.options.message}</p>
      </Dialog>
    </ConfirmContext.Provider>
  );
};

export function useConfirm(): ConfirmFn {
  const context = useContext(ConfirmContext);
  if (!context) {
    return async ({ message }) => window.confirm(message);
  }
  return context;
}
