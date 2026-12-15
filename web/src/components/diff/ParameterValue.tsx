import { useState } from "react";
import { humanizeIdentifier } from "../../core/formatLabel";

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

export function formatSigned(value: number, precision = 4): string {
  const formatted = Number(value.toPrecision(precision));
  if (Object.is(formatted, -0) || formatted === 0) return "0";
  return `${formatted > 0 ? "+" : ""}${formatted}`;
}

export function gridRange(rows: number[][]): string {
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

export function recordColumns(records: Record<string, unknown>[]): string[] {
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

export function NumericGridTable({ rows, label }: { rows: number[][]; label: string }) {
  const cols = rows[0]?.length ?? 0;
  return (
    <table className="value-grid value-grid--compact" aria-label={label}>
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

export function RecordArrayTable({ records, label }: { records: Record<string, unknown>[]; label: string }) {
  const columns = recordColumns(records);
  return (
    <table className="value-grid value-grid--compact value-records" aria-label={label}>
      <thead>
        <tr>
          {columns.map((col) => (
            <th key={col} scope="col" title={col} data-col={col}>
              {humanizeIdentifier(col, { compact: true })}
            </th>
          ))}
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

export function summarizeValue(value: object): { summary: string; detail?: string } {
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

export function StructuredBody({ value, label }: { value: object; label: string }) {
  if (isNumericGrid(value)) return <NumericGridTable rows={value} label={label} />;
  if (isNumericVector(value)) {
    const min = Math.min(...value);
    const max = Math.max(...value);
    const span = Math.max(max - min, 1e-6);
    const w = 180;
    const h = 56;
    const padX = 10;
    const padY = 10;
    const pts = value.length >= 2
      ? value
          .map((v, i) => {
            const x = padX + (i / (value.length - 1)) * (w - padX * 2);
            const y = padY + (1 - (v - min) / span) * (h - padY * 2);
            return `${x.toFixed(1)},${y.toFixed(1)}`;
          })
          .join(" ")
      : "";
    return (
      <div className="vector-structured-split">
        <table className="value-grid value-grid--compact" aria-label={label}>
          <thead>
            <tr><th>Index</th><th>Value</th></tr>
          </thead>
          <tbody>
            {value.map((item, idx) => (
              <tr key={idx}><th scope="row">#{idx + 1}</th><td title={String(item)}>{formatScalar(item)}</td></tr>
            ))}
          </tbody>
        </table>
        {pts && (
          <div className="vector-spark-card">
            <svg className="vector-spark-svg" viewBox={`0 0 ${w} ${h}`} role="img" aria-label={`${label} profile`}>
              <polyline points={pts} className="grid-line-head grid-series-stroke-0 is-emphasized" />
              {value.map((v, i) => {
                const x = padX + (i / (value.length - 1)) * (w - padX * 2);
                const y = padY + (1 - (v - min) / span) * (h - padY * 2);
                return (
                  <circle key={i} cx={x} cy={y} r="2.4" className="grid-point-head grid-series-fill-0">
                    <title>{`#${i + 1}: ${formatScalar(v)}`}</title>
                  </circle>
                );
              })}
            </svg>
            <span className="vector-spark-range mono">{vectorRange(value)}</span>
          </div>
        )}
      </div>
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
