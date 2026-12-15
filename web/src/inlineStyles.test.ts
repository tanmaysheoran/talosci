import { describe, expect, it } from "vitest";

// Ratchet baseline: existing legacy inline `style={{` counts per file.
// Any reduction is welcome; increasing a count or adding inline styles to a new file fails this test.
const MAX_INLINE_STYLES: Record<string, number> = {
  "components/charts/DagGraph.tsx": 19,
  "components/charts/LapCharts.tsx": 11,
  "components/cad/Viewport3D.tsx": 5,
  "pages/AuditLedgerPage.tsx": 15,
  "pages/BranchesPage.tsx": 16,
  "pages/DiffReviewPage.tsx": 2,
  "viewers/replay/ReplayViewer.tsx": 1,
};

const sources = import.meta.glob("./**/*.tsx", {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

describe("inline styles ratchet", () => {
  it("never increases inline style={{}} counts in any component", () => {
    const violations: string[] = [];
    let total = 0;

    for (const [key, content] of Object.entries(sources)) {
      const rel = key.replace(/^\.\//, "");
      const count = (content.match(/style=\{\{/g) ?? []).length;
      total += count;
      const limit = MAX_INLINE_STYLES[rel] ?? 0;
      if (count > limit) {
        violations.push(`${rel}: found ${count} inline style={{}} uses (max allowed: ${limit})`);
      }
    }

    expect(Object.keys(sources).length).toBeGreaterThan(20);
    expect(violations).toEqual([]);
    expect(total).toBeLessThanOrEqual(71);
  });
});
