export interface Prepared<T> {
  item: T;
  name: string;
  full: string;
  extra: string;
}

export interface Searchable {
  name: string;
  full?: string;
  extra?: string;
}

const SEPARATORS = new Set(["/", "_", "-", ".", " "]);
const SUBSTRING = 3;
const SUBSEQUENCE = 4;

export function prepare<T>(items: readonly T[], read: (item: T) => Searchable): Prepared<T>[] {
  return items.map((item) => {
    const { name, full = name, extra = "" } = read(item);
    return { item, name: name.toLowerCase(), full: full.toLowerCase(), extra: extra.toLowerCase() };
  });
}

function startsWord(text: string, query: string): boolean {
  for (let at = text.indexOf(query); at >= 0; at = text.indexOf(query, at + 1)) {
    if (at === 0 || SEPARATORS.has(text[at - 1])) return true;
  }
  return false;
}

function isSubsequence(text: string, query: string): boolean {
  let from = 0;
  for (const letter of query) {
    from = text.indexOf(letter, from) + 1;
    if (from === 0) return false;
  }
  return true;
}

export function matchScore(query: string, name: string, full: string = name): number | null {
  if (name === query || full === query) return 0;
  if (name.startsWith(query)) return 1;
  if (startsWord(full, query)) return 2;
  if (full.includes(query)) return SUBSTRING;
  return isSubsequence(full, query) ? SUBSEQUENCE : null;
}

function shorterFirst<T>(a: Prepared<T>, b: Prepared<T>): number {
  return a.full.length - b.full.length || (a.full < b.full ? -1 : a.full > b.full ? 1 : 0);
}

export function rankItems<T>(prepared: readonly Prepared<T>[], query: string, cap: number): T[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return prepared.slice(0, cap).map(({ item }) => item);
  const buckets: Prepared<T>[][] = [[], [], [], [], []];
  for (const entry of prepared) {
    let score = matchScore(needle, entry.name, entry.full);
    if ((score === null || score > SUBSTRING) && entry.extra.includes(needle)) score = SUBSTRING;
    if (score !== null) buckets[score].push(entry);
  }
  const found: T[] = [];
  for (const bucket of buckets) {
    if (found.length >= cap) break;
    for (const entry of bucket.sort(shorterFirst).slice(0, cap - found.length)) found.push(entry.item);
  }
  return found;
}
