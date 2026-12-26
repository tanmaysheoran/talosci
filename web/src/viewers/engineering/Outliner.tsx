import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { MenuButton, useMenu, type OpenMenu } from "../../components/ui/Menu";
import { SortHeader } from "../../components/ui/SortHeader";
import type { ScenePart } from "../../core/formatPreview";
import type { SortState } from "../../core/sorting";
import type { ListSelection } from "../../core/useListSelection";
import { ROW_HEIGHT, rowSegments, scrollTopFor, visibleRange } from "./outlinerRows";
import { hiddenCount, type PartSet } from "./partVisibility";
import "./outliner.css";

const FILTER_FROM = 10;

export interface OutlinerProps {
  parts: readonly ScenePart[];
  order: readonly number[];
  selection: ListSelection;
  hidden: PartSet;
  /** Whether the hidden parts are exactly those the source file had hidden. */
  hiddenAsSaved: boolean;
  hasSurface: boolean;
  query: string;
  onQuery: (query: string) => void;
  sort: SortState;
  onSort: (column: string) => void;
  /** The part to scroll to. A new object scrolls again. */
  revealed: { part: number } | null;
  onToggleHidden: (part: number) => void;
  onFocusPart: (part: number) => void;
  onShowAll: () => void;
  menuFor: (part: number) => OpenMenu;
}

const EYE = "M3 12s3.5-6 9-6 9 6 9 6-3.5 6-9 6-9-6-9-6Zm9 2.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Z";

function EyeIcon({ hidden }: { hidden: boolean }) {
  return <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.65"
    strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={hidden ? `${EYE}M5 19 19 5` : EYE} /></svg>;
}

function Gap({ rows }: { rows: number }) {
  const cell = useRef<HTMLTableCellElement>(null);
  useLayoutEffect(() => { cell.current!.style.height = `${rows * ROW_HEIGHT}px`; }, [rows]);
  return <tr className="outliner-gap" aria-hidden="true"><td ref={cell} colSpan={6} /></tr>;
}

function Row({ part, index, position, hidden, hasSurface, selection, onToggleHidden, onFocusPart, menuFor }: {
  part: ScenePart;
  index: number;
  position: number;
  hidden: boolean;
} & Pick<OutlinerProps, "hasSurface" | "selection" | "onToggleHidden" | "onFocusPart" | "menuFor">) {
  const { contextMenuHandler } = useMenu();
  const id = String(index);
  const build = () => menuFor(index);
  return <tr {...selection.rowProps(id)} aria-rowindex={position + 2} onContextMenu={contextMenuHandler(build)}
    onDoubleClick={() => onFocusPart(index)} className={hidden ? "is-hidden" : undefined}>
    {hasSurface && <td className="outliner-eye">{part.triangle_count > 0 && <button type="button" tabIndex={-1}
      aria-pressed={!hidden} aria-label={`${part.name} visible`} title={hidden ? "Show" : "Hide (H)"}
      onClick={() => onToggleHidden(index)}><EyeIcon hidden={hidden} /></button>}</td>}
    <td className="outliner-source num">{index + 1}</td>
    <td className="outliner-name" title={part.name}>{part.name}</td>
    <td className="outliner-material" title={part.material}>{part.material}</td>
    <td className="outliner-triangles num">{part.triangle_count > 0 && part.triangle_count.toLocaleString()}</td>
    <td className="outliner-menu"><MenuButton label={`${part.name} actions`} build={build} /></td>
  </tr>;
}

export function Outliner({
  parts, order, selection, hidden, hiddenAsSaved, hasSurface, query, onQuery, sort, onSort, revealed,
  onToggleHidden, onFocusPart, onShowAll, menuFor,
}: OutlinerProps) {
  const scroller = useRef<HTMLDivElement>(null);
  const [range, setRange] = useState(() => visibleRange(0, 0, order.length));
  const tabStop = useMemo(
    () => order.findIndex((part) => selection.rowProps(String(part)).tabIndex === 0),
    [order, selection],
  );
  const measure = () => {
    const element = scroller.current!;
    const next = visibleRange(element.scrollTop, element.clientHeight, order.length);
    setRange((previous) => previous.first === next.first && previous.last === next.last ? previous : next);
  };
  const scrollTo = (position: number) => {
    const element = scroller.current!;
    const head = element.querySelector("thead")!.offsetHeight;
    element.scrollTop = scrollTopFor(position, element.scrollTop, element.clientHeight - head);
    measure();
  };

  useLayoutEffect(() => {
    measure();
    const observed = new ResizeObserver(measure);
    observed.observe(scroller.current!);
    return () => observed.disconnect();
  }, [order]);

  useLayoutEffect(() => {
    const position = revealed ? order.indexOf(revealed.part) : -1;
    if (position >= 0) scrollTo(position);
  }, [revealed]);

  const hiddenParts = hiddenCount(hidden);
  const status = [
    order.length < parts.length ? `${order.length.toLocaleString()} of ${parts.length.toLocaleString()}` : parts.length.toLocaleString(),
    selection.selected.size > 1 && `${selection.selected.size.toLocaleString()} selected`,
    hiddenParts > 0 && `${hiddenParts.toLocaleString()} hidden${hiddenAsSaved ? " in the source file" : ""}`,
  ].filter(Boolean).join(" · ");
  const headings = { sort, onToggle: onSort };

  return <section className="engineering-outliner" aria-label="Parts">
    <div className="outliner-head">
      <h3>Parts</h3>
      <span className="muted num" role="status">{status}</span>
      {hidden.size > 0 && <button type="button" className="btn btn-sm" title="Show all (Alt+H)" onClick={onShowAll}>Show all</button>}
    </div>
    {parts.length > FILTER_FROM && <input type="search" className="outliner-filter" aria-label="Filter parts"
      placeholder="Filter by name, material or ID" value={query} onChange={(event) => onQuery(event.target.value)} />}
    <div className="outliner-scroll" ref={scroller} onScroll={measure}>
      <table className="data-table" role="grid" aria-label="Parts" aria-multiselectable="true" aria-rowcount={order.length + 1}>
        <thead><tr>
          {hasSurface && <th className="outliner-eye" aria-label="Visible" />}
          <SortHeader column="source" label="#" className="outliner-source" {...headings} />
          <SortHeader column="name" label="Name" className="outliner-name" {...headings} />
          <SortHeader column="material" label="Material" className="outliner-material" {...headings} />
          <SortHeader column="triangles" label="Triangles" className="outliner-triangles" {...headings} />
          <th className="outliner-menu" aria-label="Actions" />
        </tr></thead>
        <tbody onKeyDownCapture={(event) => {
          if (event.key === "Home") flushSync(() => scrollTo(0));
          if (event.key === "End") flushSync(() => scrollTo(order.length - 1));
        }}>
          {rowSegments(order.length, range, tabStop).map((segment, at) => "gap" in segment
            ? <Gap key={`gap-${at}`} rows={segment.gap} />
            : <Row key={order[segment.row]} part={parts[order[segment.row]]} index={order[segment.row]} position={segment.row}
                hidden={hidden.has(order[segment.row])}
                {...{ hasSurface, selection, onToggleHidden, onFocusPart, menuFor }} />)}
        </tbody>
      </table>
      {!order.length && <p className="muted">No parts match.</p>}
    </div>
  </section>;
}
