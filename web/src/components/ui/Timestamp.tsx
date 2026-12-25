import React from "react";
import { setSharesOffset, setTimeView, useSharesOffset, useTimeView } from "../../core/timePreferences";
import { TIME_VIEWS, formatOffset, formatTimestamp, localOffset, type TimeView } from "../../core/timestamps";

export const Timestamp: React.FC<{ value: string; precision?: "minutes" | "seconds" }> = ({ value, precision }) => {
  const view = useTimeView();
  return <time dateTime={value} title={value}>{formatTimestamp(value, view, precision)}</time>;
};

export const TimeViewPicker: React.FC = () => {
  const view = useTimeView();
  return (
    <label className="time-view">
      <span>Times</span>
      <select className="ref-select" value={view} onChange={(event) => setTimeView(event.target.value as TimeView)}>
        {TIME_VIEWS.map((option) => <option key={option.id} value={option.id}>{option.label}</option>)}
      </select>
    </label>
  );
};

export const ShareOffset: React.FC<{ disabled?: boolean }> = ({ disabled }) => {
  const shared = useSharesOffset();
  return (
    <label className="form-checkbox" title="Stored permanently in the snapshot and visible to everyone with access.">
      <input
        type="checkbox"
        checked={shared}
        disabled={disabled}
        onChange={(event) => setSharesOffset(event.target.checked)}
      />
      <span>Record my UTC offset ({formatOffset(localOffset())}) in commits and merges from this browser</span>
    </label>
  );
};
