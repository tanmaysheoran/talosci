import { useState } from "react";

export function isStructuredValue(value: unknown): boolean {
  return value !== null && typeof value === "object";
}

export function isNumericGrid(value: unknown): value is number[][] {
  if (!Array.isArray(value) || value.length === 0) return false;
  const first = value[0];
  return Array.isArray(first) && first.length > 0 && value.every((row) =>
    Array.isArray(row) && row.length === first.length && row.every((cell) => typeof cell === "number" && Number.isFinite(cell)));
}

export function isNumericVector(value: unknown): value is number[] {
  return Array.isArray(value) && value.length > 0 && value.every((item) => typeof item === "number" && Number.isFinite(item));
}

export function isRecordArray(value: unknown): value is Record<string, unknown>[] {
  if (!Array.isArray(value) || value.length === 0) return false;
  return value.every((item) => {
    if (item === null || typeof item !== "object" || Array.isArray(item)) return false;
    return Object.values(item).every((field) => field === null || typeof field !== "object");
  });
}

export function formatScalar(value: unknown): string {
  if (value === null || value === undefined) return "—";
  if (typeof value === "number") {
    if (!Number.isFinite(value)) return String(value);
    if (Number.isInteger(value)) return String(value);
    return Number(value.toPrecision(5)).toString();
  }
  if (typeof value === "boolean") return value ? "true" : "false";
  return String(value);
}

function formatSigned(value: number, precision = 4): string {
  const formatted = Number(value.toPrecision(precision));
  if (Object.is(formatted, -0) || formatted === 0) return "0";
  return `${formatted > 0 ? "+" : ""}${formatted}`;
}

function gridRange(rows: number[][]): string {
  let min = Infinity;
  let max = -Infinity;
  for (const row of rows) {
    for (const value of row) {
      if (value < min) min = value;
      if (value > max) max = value;
    }
  }
  return min === max ? formatScalar(min) : `${formatScalar(min)} – ${formatScalar(max)}`;
}

function vectorRange(values: number[]): string {
  let min = Infinity;
  let max = -Infinity;
  for (const value of values) {
    if (value < min) min = value;
    if (value > max) max = value;
  }
  return min === max ? formatScalar(min) : `${formatScalar(min)} – ${formatScalar(max)}`;
}

/**
 * Converts simple Python literal syntax (single-quoted strings, True/False/None,
 * tuples) into JSON without eval so legacy reports render as structured tables.
 */
function pythonLiteralToJson(input: string): string | null {
  let out = "";
  let i = 0;
  const n = input.length;

  while (i < n) {
    const ch = input[i];
    if (ch === "'" || ch === '"') {
      const quote = ch;
      out += '"';
      i += 1;
      let closed = false;
      while (i < n) {
        const c = input[i];
        if (c === "\\") {
          const next = input[i + 1];
          if (next === undefined) return null;
          if (next === "'") out += "'";
          else if (next === '"') out += '\\"';
          else out += `\\${next}`;
          i += 2;
          continue;
        }
        if (c === quote) {
          out += '"';
          i += 1;
          closed = true;
          break;
        }
        if (c === '"') out += '\\"';
        else out += c;
        i += 1;
      }
      if (!closed) return null;
      continue;
    }

    if (ch === "(") {
      out += "[";
      i += 1;
      continue;
    }
    if (ch === ")") {
      out += "]";
      i += 1;
      continue;
    }
    if (ch === "," ) {
      let j = i + 1;
      while (j < n && /\s/.test(input[j])) j += 1;
      if (input[j] === "]" || input[j] === "}" || input[j] === ")") {
        i += 1;
        continue;
      }
    }

    if (/[A-Za-z_]/.test(ch)) {
      let j = i + 1;
      while (j < n && /[A-Za-z0-9_]/.test(input[j])) j += 1;
      const ident = input.slice(i, j);
      if (ident === "True") out += "true";
      else if (ident === "False") out += "false";
      else if (ident === "None") out += "null";
      else return null;
      i = j;
      continue;
    }

    out += ch;
    i += 1;
  }
  return out;
}

export function parseStructuredText(text: string): { ok: true; value: unknown } | { ok: false } {
  const trimmed = text.trim();
  if (!trimmed || (trimmed[0] !== "[" && trimmed[0] !== "{")) return { ok: false };
  try {
    return { ok: true, value: JSON.parse(trimmed) };
  } catch {
    const converted = pythonLiteralToJson(trimmed);
    if (!converted) return { ok: false };
    try {
      return { ok: true, value: JSON.parse(converted) };
    } catch {
      return { ok: false };
    }
  }
}

function recordColumns(records: Record<string, unknown>[]): string[] {
  const seen = new Set<string>();
  const cols: string[] = [];
  for (const record of records) {
    for (const key of Object.keys(record)) {
      if (!seen.has(key)) {
        seen.add(key);
        cols.push(key);
      }
    }
  }
  return cols;
}

function NumericGridTable({ rows, label }: { rows: number[][]; label: string }) {
  const cols = rows[0]?.length ?? 0;
  return (
    <table className="value-grid" aria-label={label}>
      <thead>
        <tr>
          <th aria-label="Row" />
          {Array.from({ length: cols }, (_, c) => <th key={c} scope="col">C{c + 1}</th>)}
        </tr>
      </thead>
      <tbody>
        {rows.map((row, r) => (
          <tr key={r}>
            <th scope="row">R{r + 1}</th>
            {row.map((cell, c) => (
              <td key={c} title={String(cell)}>{formatScalar(cell)}</td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function RecordArrayTable({ records, label }: { records: Record<string, unknown>[]; label: string }) {
  const columns = recordColumns(records);
  return (
    <table className="value-grid value-records" aria-label={label}>
      <thead>
        <tr>
          {columns.map((col) => <th key={col} scope="col">{col}</th>)}
        </tr>
      </thead>
      <tbody>
        {records.map((record, idx) => (
          <tr key={idx}>
            {columns.map((col) => {
              const cell = record[col];
              return <td key={col} title={cell == null ? undefined : String(cell)}>{formatScalar(cell)}</td>;
            })}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function summarizeValue(value: object): { summary: string; detail?: string } {
  if (isNumericGrid(value)) {
    return { summary: `${value.length} × ${value[0].length} grid`, detail: gridRange(value) };
  }
  if (isNumericVector(value)) {
    return { summary: `${value.length} values`, detail: vectorRange(value) };
  }
  if (isRecordArray(value)) {
    const cols = recordColumns(value).length;
    return { summary: `${value.length} ${value.length === 1 ? "record" : "records"}`, detail: `${cols} cols` };
  }
  if (Array.isArray(value)) {
    return { summary: `${value.length} ${value.length === 1 ? "item" : "items"}` };
  }
  const count = Object.keys(value).length;
  return { summary: `${count} ${count === 1 ? "field" : "fields"}` };
}

function StructuredBody({ value, label }: { value: object; label: string }) {
  if (isNumericGrid(value)) return <NumericGridTable rows={value} label={label} />;
  if (isNumericVector(value)) {
    return (
      <table className="value-grid" aria-label={label}>
        <thead>
          <tr><th>Index</th><th>Value</th></tr>
        </thead>
        <tbody>
          {value.map((item, idx) => (
            <tr key={idx}><th scope="row">#{idx + 1}</th><td title={String(item)}>{formatScalar(item)}</td></tr>
          ))}
        </tbody>
      </table>
    );
  }
  if (isRecordArray(value)) return <RecordArrayTable records={value} label={label} />;
  return <pre>{JSON.stringify(value, (_key, item) => typeof item === "bigint" ? item.toString() : item, 2)}</pre>;
}

export function ParameterValue({ value }: { value: unknown }) {
  const [open, setOpen] = useState(false);
  if (!isStructuredValue(value)) {
    const exact = value === null || value === undefined ? undefined : String(value);
    return <span className="scalar-value" title={exact}>{formatScalar(value)}</span>;
  }

  if (isNumericVector(value) && value.length <= 4) {
    const exact = `[${value.join(", ")}]`;
    return <span className="scalar-value" title={exact}>[{value.map((v) => formatScalar(v)).join(", ")}]</span>;
  }

  const obj = value as object;
  const { summary, detail } = summarizeValue(obj);
  return (
    <details className="parameter-value" onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary>{summary}{detail && <small>{detail}</small>}</summary>
      {open && <div className="value-scroll"><StructuredBody value={obj} label={`${summary}, exact values`} /></div>}
    </details>
  );
}

interface ParameterDiffItemProps {
  keyPath: string;
  oldValue: unknown;
  newValue: unknown;
  numericDelta?: number | null;
  pctDelta?: number | null;
}

export function ParameterDiffItem({ keyPath, oldValue, newValue, numericDelta, pctDelta }: ParameterDiffItemProps) {
  const [open, setOpen] = useState(false);
  const [gridView, setGridView] = useState<"delta" | "head" | "base">("delta");
  const [sideView, setSideView] = useState<"head" | "base">("head");

  // Matching-dimension 2D numeric grids (cd_grid, cl_grid, front_balance_grid)
  if (isNumericGrid(oldValue) && isNumericGrid(newValue)
    && oldValue.length === newValue.length && oldValue[0].length === newValue[0].length) {
    const rows = newValue.length;
    const cols = newValue[0].length;
    const deltaGrid = newValue.map((row, r) => row.map((val, c) => val - oldValue[r][c]));
    let sum = 0;
    for (const row of deltaGrid) for (const d of row) sum += d;
    const meanDelta = sum / (rows * cols);

    return (
      <details className="param-structured" onToggle={(event) => setOpen(event.currentTarget.open)}>
        <summary className="param-structured-summary">
          <span className="param-key">{keyPath}</span>
          <span className="param-structured-meta">
            <span className="param-badge">{rows} × {cols} grid</span>
            <span className="param-delta">mean Δ {formatSigned(meanDelta)}</span>
          </span>
        </summary>
        {open && (
          <div className="param-structured-body">
            <div className="param-structured-bar">
              <div className="cad-seg-bar" role="group" aria-label={`${keyPath} matrix view`}>
                {(["delta", "head", "base"] as const).map((mode) => (
                  <button key={mode} type="button" aria-pressed={gridView === mode}
                    className={`cad-seg-btn ${gridView === mode ? "is-active" : ""}`}
                    onClick={() => setGridView(mode)}>
                    {mode === "delta" ? "Delta" : mode === "head" ? "Head" : "Base"}
                  </button>
                ))}
              </div>
              <span className="param-structured-range">
                {gridView === "delta" ? `Δ ${gridRange(deltaGrid)}` : gridRange(gridView === "head" ? newValue : oldValue)}
              </span>
            </div>
            <div className="value-scroll">
              <table className="value-grid" aria-label={`${keyPath} ${gridView} matrix`}>
                <thead>
                  <tr>
                    <th aria-label="Row" />
                    {Array.from({ length: cols }, (_, c) => <th key={c} scope="col">C{c + 1}</th>)}
                  </tr>
                </thead>
                <tbody>
                  {newValue.map((row, r) => (
                    <tr key={r}>
                      <th scope="row">R{r + 1}</th>
                      {row.map((headVal, c) => {
                        const baseVal = oldValue[r][c];
                        const delta = deltaGrid[r][c];
                        const text = gridView === "delta" ? formatSigned(delta)
                          : formatScalar(gridView === "head" ? headVal : baseVal);
                        return (
                          <td key={c} title={`Base: ${baseVal} → Head: ${headVal} (Δ ${formatSigned(delta, 5)})`}>
                            {text}
                          </td>
                        );
                      })}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        )}
      </details>
    );
  }

  // Short 1D numeric vectors (e.g. sector_times_s)
  if (isNumericVector(oldValue) && isNumericVector(newValue) && oldValue.length <= 4 && newValue.length <= 4) {
    const deltas = oldValue.length === newValue.length
      ? newValue.map((v, i) => formatSigned(v - oldValue[i]))
      : null;
    return (
      <div className="param-item param-item--stack">
        <div className="param-item-head">
          <span className="param-key">{keyPath}</span>
          {deltas && <span className="param-delta">Δ [{deltas.join(", ")}]</span>}
        </div>
        <div className="param-flow">
          <span className="param-old" title={`[${oldValue.join(", ")}]`}>[{oldValue.map((v) => formatScalar(v)).join(", ")}]</span>
          <span className="param-arrow" aria-hidden="true">→</span>
          <span className="param-new" title={`[${newValue.join(", ")}]`}>[{newValue.map((v) => formatScalar(v)).join(", ")}]</span>
        </div>
      </div>
    );
  }

  // Other structured values (e.g. points record arrays, nested dicts)
  if (isStructuredValue(oldValue) || isStructuredValue(newValue)) {
    const primary = isStructuredValue(newValue) ? (newValue as object) : (oldValue as object);
    const { summary, detail } = summarizeValue(primary);
    const hasBoth = isStructuredValue(oldValue) && isStructuredValue(newValue);
    const activeValue = sideView === "head" ? newValue : oldValue;
    return (
      <details className="param-structured" onToggle={(event) => setOpen(event.currentTarget.open)}>
        <summary className="param-structured-summary">
          <span className="param-key">{keyPath}</span>
          <span className="param-structured-meta">
            <span className="param-badge">{summary}</span>
            {detail && <span className="param-structured-range">{detail}</span>}
          </span>
        </summary>
        {open && (
          <div className="param-structured-body">
            {hasBoth && (
              <div className="param-structured-bar">
                <div className="cad-seg-bar" role="group" aria-label={`${keyPath} snapshot`}>
                  {(["head", "base"] as const).map((side) => (
                    <button key={side} type="button" aria-pressed={sideView === side}
                      className={`cad-seg-btn ${sideView === side ? "is-active" : ""}`}
                      onClick={() => setSideView(side)}>
                      {side === "head" ? "Head" : "Base"}
                    </button>
                  ))}
                </div>
              </div>
            )}
            <div className="value-scroll">
              {isStructuredValue(activeValue)
                ? <StructuredBody value={activeValue as object} label={`${keyPath} ${sideView}`} />
                : <span className="scalar-value">{formatScalar(activeValue)}</span>}
            </div>
          </div>
        )}
      </details>
    );
  }

  // Scalar parameter row
  return (
    <div className="param-item">
      <span className="param-key">{keyPath}</span>
      <div className="param-flow">
        <span className="param-old" title={oldValue == null ? undefined : String(oldValue)}>{formatScalar(oldValue)}</span>
        <span className="param-arrow" aria-hidden="true">→</span>
        <span className="param-new" title={newValue == null ? undefined : String(newValue)}>{formatScalar(newValue)}</span>
        {numericDelta != null && (
          <span className="param-delta">
            {numericDelta > 0 ? "+" : ""}{Number(numericDelta.toFixed(4))}
            {pctDelta != null && ` (${pctDelta >= 0 ? "+" : ""}${pctDelta.toFixed(1)}%)`}
          </span>
        )}
      </div>
    </div>
  );
}
