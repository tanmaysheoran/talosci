export interface ParsedAuthor {
  name: string;
  email: string | null;
}

export function parseAuthor(raw: string): ParsedAuthor {
  const trimmed = raw.trim();
  const match = trimmed.match(/^(.*?)\s*<([^<>\s]+@[^<>\s]+)>\s*$/);
  if (match) {
    const name = match[1].trim();
    const email = match[2].trim();
    return { name: name || email, email };
  }
  return { name: trimmed || "unknown", email: null };
}
