export const RECENT_CAP = 8;
const PREFIX = "talosci-recent:";

export function projectRecents(): string {
  return "projects";
}

export function fileRecents(repo: string): string {
  return `files:${repo}`;
}

export function readRecent(key: string): string[] {
  try {
    const saved: unknown = JSON.parse(window.localStorage.getItem(PREFIX + key) ?? "[]");
    return Array.isArray(saved)
      ? saved.filter((entry): entry is string => typeof entry === "string").slice(0, RECENT_CAP)
      : [];
  } catch {
    return [];
  }
}

export function pushRecent(key: string, value: string): void {
  try {
    const next = [value, ...readRecent(key).filter((entry) => entry !== value)].slice(0, RECENT_CAP);
    window.localStorage.setItem(PREFIX + key, JSON.stringify(next));
  } catch {
  }
}
