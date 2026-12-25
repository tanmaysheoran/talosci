export type TimeView = "local" | "utc" | "author";

export const TIME_VIEWS: { id: TimeView; label: string }[] = [
  { id: "local", label: "My time" },
  { id: "utc", label: "UTC" },
  { id: "author", label: "Author time" },
];

export const UNRECORDED = "UTC, or author offset not recorded";

const RFC3339 = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(?::\d{2}(?:\.\d+)?)?(Z|[+-]\d{2}:\d{2})$/;

function offsetMinutes(text: string): number {
  if (text === "Z") return 0;
  const minutes = Number(text.slice(1, 3)) * 60 + Number(text.slice(4, 6));
  return text[0] === "-" ? -minutes : minutes;
}

export function formatOffset(minutes: number): string {
  const size = Math.abs(minutes);
  const part = (value: number) => String(value).padStart(2, "0");
  return `${minutes < 0 ? "-" : "+"}${part(Math.floor(size / 60))}:${part(size % 60)}`;
}

/** Minutes east of UTC in this browser at the given instant. */
export function localOffset(at: Date = new Date()): number {
  return -at.getTimezoneOffset() || 0;
}

export function formatTimestamp(
  value: string,
  view: TimeView,
  precision: "minutes" | "seconds" = "minutes",
): string {
  const recorded = RFC3339.exec(value)?.[1];
  const instant = Date.parse(value);
  if (recorded === undefined || Number.isNaN(instant)) return value;
  const minutes = view === "utc"
    ? 0
    : view === "author" ? offsetMinutes(recorded) : localOffset(new Date(instant));
  const clock = new Date(instant + minutes * 60_000)
    .toISOString()
    .slice(0, precision === "seconds" ? 19 : 16)
    .replace("T", " ");
  const text = `${clock} ${formatOffset(minutes)}`;
  return view === "author" && minutes === 0 ? `${text} (${UNRECORDED})` : text;
}
