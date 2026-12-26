import type { SortState } from "../../core/sorting";

export interface SortHeaderProps {
  column: string;
  label: string;
  sort: SortState;
  onToggle: (column: string) => void;
  className?: string;
}

export function SortHeader({ column, label, sort, onToggle, className }: SortHeaderProps) {
  const active = sort.column === column;
  const ascending = sort.direction === "asc";
  return (
    <th
      scope="col"
      className={className}
      aria-sort={active ? (ascending ? "ascending" : "descending") : undefined}
    >
      <button type="button" className="sort-header" onClick={() => onToggle(column)}>
        {label}
        <span className="sort-arrow" aria-hidden="true">{active ? (ascending ? "↑" : "↓") : ""}</span>
      </button>
    </th>
  );
}
