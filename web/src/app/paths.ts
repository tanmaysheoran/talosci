const HEX64 = /^[0-9a-f]{64}$/i;

export function encodeSegments(path: string): string {
  return path
    .split("/")
    .filter((segment) => segment.length > 0)
    .map((segment) => encodeURIComponent(segment))
    .join("/");
}

export function decodeSplatSegments(splat: string | undefined): string[] {
  if (!splat) return [];
  return splat.split("/").filter((segment) => segment.length > 0);
}

export function dashboardPath(): string {
  return "/";
}

export function newProjectPath(): string {
  return "/new";
}

export function accountSettingsPath(): string {
  return "/settings";
}

export function repoPath(repo: string): string {
  return `/${encodeURIComponent(repo)}`;
}

export function treePath(repo: string, ref: string, path = ""): string {
  const encodedRef = encodeSegments(ref);
  const encodedPath = encodeSegments(path);
  return encodedPath
    ? `/${encodeURIComponent(repo)}/tree/${encodedRef}/${encodedPath}`
    : `/${encodeURIComponent(repo)}/tree/${encodedRef}`;
}

export function blobPath(repo: string, ref: string, path: string): string {
  const encodedRef = encodeSegments(ref);
  const encodedPath = encodeSegments(path);
  return `/${encodeURIComponent(repo)}/blob/${encodedRef}/${encodedPath}`;
}

export function commitsPath(repo: string, ref?: string): string {
  if (!ref) return `/${encodeURIComponent(repo)}/commits`;
  return `/${encodeURIComponent(repo)}/commits/${encodeSegments(ref)}`;
}

export type CompareView = "review" | "models" | "replay" | "report";

export function comparePath(repo: string, base: string, head: string, view?: CompareView): string {
  const range = `${encodeSegments(base)}...${encodeSegments(head)}`;
  const baseUrl = `/${encodeURIComponent(repo)}/compare/${range}`;
  return view && view !== "review" ? `${baseUrl}?view=${encodeURIComponent(view)}` : baseUrl;
}

export function actionsPath(repo: string): string {
  return `/${encodeURIComponent(repo)}/actions`;
}

export function pullsPath(repo: string): string {
  return `/${encodeURIComponent(repo)}/pulls`;
}

export function pullDetailPath(repo: string, number: number | string): string {
  return `/${encodeURIComponent(repo)}/pulls/${encodeURIComponent(String(number))}`;
}

export function runPath(repo: string, runId: string): string {
  return `/${encodeURIComponent(repo)}/actions/${encodeURIComponent(runId)}`;
}

export function branchesPath(repo: string): string {
  return `/${encodeURIComponent(repo)}/branches`;
}

export function auditPath(repo: string): string {
  return `/${encodeURIComponent(repo)}/audit`;
}

export function repoSettingsPath(repo: string): string {
  return `/${encodeURIComponent(repo)}/settings`;
}

export function splitRefPath(
  segmentsInput: string | readonly string[],
  branches: readonly string[],
): { ref: string; path: string } {
  const segments = typeof segmentsInput === "string"
    ? decodeSplatSegments(segmentsInput)
    : segmentsInput.filter((segment) => segment.length > 0);
  if (segments.length === 0) return { ref: "", path: "" };

  const branchSet = new Set(branches);
  let matchedLen = 0;
  for (let len = segments.length; len >= 1; len--) {
    const candidate = segments.slice(0, len).join("/");
    if (branchSet.has(candidate)) {
      matchedLen = len;
      break;
    }
  }
  if (matchedLen > 0) {
    return {
      ref: segments.slice(0, matchedLen).join("/"),
      path: segments.slice(matchedLen).join("/"),
    };
  }
  return {
    ref: segments[0],
    path: segments.slice(1).join("/"),
  };
}

function isKnownRef(value: string, branchSet: Set<string>): boolean {
  return branchSet.has(value) || HEX64.test(value) || value === "HEAD";
}

export function parseRange(
  range: string | undefined,
  branches: readonly string[] = [],
): { base: string; head: string } | null {
  if (!range) return null;
  const branchSet = new Set(branches);
  let best: { base: string; head: string; score: number } | null = null;
  let idx = range.indexOf("...");
  while (idx !== -1) {
    const base = range.slice(0, idx);
    const head = range.slice(idx + 3);
    if (base.length > 0 && head.length > 0) {
      let score = 0;
      if (isKnownRef(base, branchSet)) score += 2;
      if (isKnownRef(head, branchSet)) score += 2;
      if (best === null || score > best.score) {
        best = { base, head, score };
      }
    }
    idx = range.indexOf("...", idx + 1);
  }
  return best ? { base: best.base, head: best.head } : null;
}
