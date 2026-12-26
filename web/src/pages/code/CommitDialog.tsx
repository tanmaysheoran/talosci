import { useId, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { ShareOffset } from "../../components/ui/Timestamp";

const LISTED = 10;

export interface CommitRequest {
  title: string;
  description: string;
  submitLabel: string;
  danger?: boolean;
  field?: {
    label: string;
    initial: string;
    placeholder?: string;
    selection?: [number, number];
    folders?: readonly string[];
  };
  paths?: readonly string[];
  message: (value: string) => string;
  submit: (value: string, message: string) => Promise<unknown>;
}

export function CommitDialog({ request, onClose }: { request: CommitRequest; onClose: () => void }) {
  const { title, description, submitLabel, danger, field, paths, submit } = request;
  const id = useId();
  const valueInput = useRef<HTMLInputElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const [value, setValue] = useState(field?.initial ?? "");
  const [typedMessage, setTypedMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const message = typedMessage ?? request.message(value);

  useLayoutEffect(() => {
    const input = valueInput.current;
    if (!input) return cancelButton.current?.focus();
    input.focus();
    input.setSelectionRange(...(field?.selection ?? [0, input.value.length]));
  }, []);

  const close = () => {
    if (!busy) onClose();
  };

  const onSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    if (!message.trim()) return setError("Commit message is required.");
    setBusy(true);
    setError("");
    try {
      await submit(value, message.trim());
      onClose();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
      setBusy(false);
    }
  };

  return (
    <Dialog
      open
      title={title}
      description={description}
      onClose={close}
      footer={
        <>
          <button ref={cancelButton} type="button" className="btn" disabled={busy} onClick={close}>Cancel</button>
          <button type="submit" form={id} className={`btn ${danger ? "btn-danger" : "btn-primary"}`} disabled={busy}>
            {busy ? "Committing…" : submitLabel}
          </button>
        </>
      }
    >
      <form id={id} className="form-dialog-fields" noValidate aria-busy={busy} onSubmit={(event) => void onSubmit(event)}>
        {paths && (
          <div className="commit-paths mono">
            <ul>
              {paths.slice(0, LISTED).map((path) => <li key={path}>{path}</li>)}
            </ul>
            {paths.length > LISTED && <p>and {(paths.length - LISTED).toLocaleString("en")} more</p>}
          </div>
        )}
        {field && (
          <label className="form-field">
            <span>{field.label}</span>
            <input
              ref={valueInput}
              className="mono"
              value={value}
              placeholder={field.placeholder}
              list={field.folders ? `${id}-folders` : undefined}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setValue(event.target.value)}
            />
            {field.folders && (
              <datalist id={`${id}-folders`}>
                {field.folders.map((folder) => <option key={folder} value={folder} />)}
              </datalist>
            )}
          </label>
        )}
        <label className="form-field">
          <span>Commit message</span>
          <input
            value={message}
            maxLength={4096}
            autoComplete="off"
            onChange={(event) => setTypedMessage(event.target.value)}
          />
        </label>
        <ShareOffset disabled={busy} />
        {error && <p className="form-error" role="alert">{error}</p>}
      </form>
    </Dialog>
  );
}
