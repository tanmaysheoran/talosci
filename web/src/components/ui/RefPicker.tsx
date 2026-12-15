import React from "react";
import type { BranchInfo, SnapshotLogEntry } from "../../types";

export const RefPicker: React.FC<{
  label?: string;
  ariaLabel?: string;
  value: string;
  branches: BranchInfo[];
  snapshots?: SnapshotLogEntry[];
  disabled?: boolean;
  variant?: "toolbar" | "field";
  onChange: (value: string) => void;
}> = ({
  label,
  ariaLabel,
  value,
  branches,
  snapshots = [],
  disabled,
  variant = "toolbar",
  onChange,
}) => {
  const isField = variant === "field";
  const maxSnapshots = isField ? 20 : 12;
  const maxMsgLen = isField ? 60 : 24;

  const branchOptions = branches.map((b) => ({ value: b.name, label: b.name }));
  const snapshotOptions = snapshots.slice(0, maxSnapshots).map((s) => ({
    value: s.id,
    label: `${s.id.slice(0, 8)} · ${s.message.slice(0, maxMsgLen)}`,
  }));
  const knownValues = new Set([
    ...branchOptions.map((o) => o.value),
    ...snapshotOptions.map((o) => o.value),
  ]);
  const customOption =
    value && !knownValues.has(value)
      ? { value, label: value.length === 64 ? value.slice(0, 10) : value }
      : null;
  const totalCount =
    branchOptions.length + snapshotOptions.length + (customOption ? 1 : 0);

  return (
    <label className={isField ? "ref-picker ref-picker--field" : "ref-picker"}>
      {label && <span className="ref-picker-label">{label}</span>}
      <select
        className="ref-select"
        value={value}
        aria-label={ariaLabel ?? label ?? "Select revision"}
        disabled={disabled || totalCount === 0}
        onChange={(event) => onChange(event.target.value)}
      >
        {!value && (
          <option value="" disabled>
            {totalCount > 0 ? "Select revision" : "No revisions"}
          </option>
        )}
        {customOption && (
          <option key={customOption.value} value={customOption.value}>
            {customOption.label}
          </option>
        )}
        {branchOptions.length > 0 && (
          <optgroup label="Branches">
            {branchOptions.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </optgroup>
        )}
        {snapshotOptions.length > 0 && (
          <optgroup label="Recent snapshots">
            {snapshotOptions.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </optgroup>
        )}
      </select>
    </label>
  );
};
