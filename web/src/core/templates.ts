import { humanizeCircuit } from "./formatLabel";

const PREFERRED = ["fsae-rear-wing", "f1-rear-wing"];

export function orderTemplates(slugs: readonly string[]): string[] {
  const rank = (slug: string) => {
    const index = PREFERRED.indexOf(slug);
    return index < 0 ? PREFERRED.length : index;
  };
  return [...slugs].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
}

export function templateLabel(slug: string): string {
  return `${humanizeCircuit(slug)} (${slug})`;
}
