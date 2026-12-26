import {
  createContext,
  useCallback,
  useContext,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type FormEvent,
  type ReactNode,
} from "react";
import { Dialog } from "./Dialog";

export interface FormField {
  name: string;
  label: string;
  initial?: string;
  placeholder?: string;
  required?: boolean;
  mono?: boolean;
  options?: { value: string; label: string }[];
  selectStem?: boolean;
}

export interface FormDialogOptions {
  title: string;
  description?: string;
  fields: FormField[];
  submitLabel: string;
  danger?: boolean;
  onSubmit: (values: Record<string, string>) => Promise<unknown>;
}

type OpenFormDialog = (options: FormDialogOptions) => Promise<boolean>;

interface PendingForm {
  id: number;
  options: FormDialogOptions;
  settle: (submitted: boolean) => void;
}

const FormDialogContext = createContext<OpenFormDialog | null>(null);

export function initialValues(fields: readonly FormField[]): Record<string, string> {
  return Object.fromEntries(fields.map(({ name, initial, options }) => [name, initial ?? options?.[0]?.value ?? ""]));
}

export function missingField(fields: readonly FormField[], values: Record<string, string>): FormField | undefined {
  return fields.find(({ name, required }) => required && !values[name]?.trim());
}

export function stemRange(value: string): [number, number] {
  const start = value.lastIndexOf("/") + 1;
  const name = value.slice(start);
  const extension = /(?:\.tar)?\.[^.]+$/i.exec(name);
  return [start, extension && extension.index > 0 ? start + extension.index : value.length];
}

function PendingFormDialog({ options, settle }: Omit<PendingForm, "id">) {
  const { title, description, fields, submitLabel, danger, onSubmit } = options;
  const formId = useId();
  const form = useRef<HTMLFormElement>(null);
  const [values, setValues] = useState(() => initialValues(fields));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const focusField = (name: string) => {
    const control = form.current?.elements.namedItem(name);
    if (control instanceof HTMLElement) control.focus();
    return control;
  };

  useLayoutEffect(() => {
    const first = fields[0];
    const control = first && focusField(first.name);
    if (!(control instanceof HTMLInputElement)) return;
    const [start, end] = first.selectStem ? stemRange(control.value) : [0, control.value.length];
    control.setSelectionRange(start, end);
  }, []);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const missing = missingField(fields, values);
    if (missing) {
      setError(`${missing.label} is required.`);
      focusField(missing.name);
      return;
    }
    setBusy(true);
    setError("");
    try {
      await onSubmit(values);
      settle(true);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
      setBusy(false);
      if (fields[0] && !form.current?.contains(document.activeElement)) focusField(fields[0].name);
    }
  };

  const cancel = () => {
    if (!busy) settle(false);
  };

  return (
    <Dialog
      open
      title={title}
      description={description}
      onClose={cancel}
      footer={
        <>
          <button type="button" className="btn" disabled={busy} onClick={cancel}>Cancel</button>
          <button
            type="submit"
            form={formId}
            className={`btn ${danger ? "btn-danger" : "btn-primary"}`}
            disabled={busy}
          >
            {submitLabel}
          </button>
        </>
      }
    >
      <form ref={form} id={formId} className="form-dialog-fields" noValidate aria-busy={busy} onSubmit={submit}>
        {fields.map((field) => {
          const shared = {
            name: field.name,
            value: values[field.name],
            "aria-required": field.required,
            className: field.mono ? "mono" : undefined,
            onChange: (event: { target: { value: string } }) => {
              const { value } = event.target;
              setValues((previous) => ({ ...previous, [field.name]: value }));
            },
          };
          return (
            <label key={field.name} className="form-field">
              <span>{field.label}</span>
              {field.options ? (
                <select {...shared} className={`form-select${field.mono ? " mono" : ""}`}>
                  {field.options.map(({ value, label }) => <option key={value} value={value}>{label}</option>)}
                </select>
              ) : (
                <input {...shared} type="text" placeholder={field.placeholder} autoComplete="off" spellCheck={!field.mono} />
              )}
            </label>
          );
        })}
        {error && <p className="form-error" role="alert">{error}</p>}
      </form>
    </Dialog>
  );
}

export function FormDialogProvider({ children }: { children: ReactNode }) {
  const [pending, setPending] = useState<PendingForm | null>(null);
  const current = useRef<PendingForm | null>(null);
  const lastId = useRef(0);

  const open = useCallback<OpenFormDialog>((options) => new Promise((resolve) => {
    current.current?.settle(false);
    lastId.current += 1;
    const form: PendingForm = {
      id: lastId.current,
      options,
      settle: (submitted) => {
        if (current.current === form) {
          current.current = null;
          setPending(null);
        }
        resolve(submitted);
      },
    };
    current.current = form;
    setPending(form);
  }), []);

  return (
    <FormDialogContext.Provider value={open}>
      {children}
      {pending && <PendingFormDialog key={pending.id} options={pending.options} settle={pending.settle} />}
    </FormDialogContext.Provider>
  );
}

export function useFormDialog(): OpenFormDialog {
  const open = useContext(FormDialogContext);
  if (!open) throw new Error("FormDialogProvider is missing.");
  return open;
}
