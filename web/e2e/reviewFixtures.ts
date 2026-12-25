import { test, type Page, type Route } from "@playwright/test";
import type {
  BranchInfo, EnrichedDiffPayload, MeshGeomDiff, RepoStatusPayload, SnapshotRecord, SnapshotsPayload,
} from "../src/types";

export const BASE_SHA = "a".repeat(64);
export const HEAD_SHA = "b".repeat(64);
export const PRIMARY_MESH = "build/rear_wing.stl";

const EMPTY_GATES = { passed: 0, warned: 0, failed: 0 };
const TIMESTAMP = "2026-01-02T03:04:05Z";

function branches(): BranchInfo[] {
  return [
    { name: "main", target: BASE_SHA, is_current: false },
    { name: "topic", target: HEAD_SHA, is_current: true },
  ];
}

function snapshotRecord(id: string, tree: string, parents: string[], message: string): SnapshotRecord {
  return {
    id,
    snapshot: {
      type: "snapshot",
      tree,
      parents,
      author: "Ada <ada@example.com>",
      actor_type: "human",
      timestamp: TIMESTAMP,
      message,
      derivations: [],
      gate_summary: EMPTY_GATES,
      tags: [],
    },
  };
}

function meshDiff(): MeshGeomDiff {
  return {
    encoding_a: "stl",
    encoding_b: "stl",
    geometry_identical: false,
    triangle_count_a: 16,
    triangle_count_b: 20,
    added_triangles: 4,
    removed_triangles: 0,
    cells_total_b: 2,
    cells_reused: 1,
    cells_decoded_a: 1,
    cells_decoded_b: 1,
    cell_reuse_ratio: 0.5,
    geom_bytes_reused: 120,
    geom_bytes_total_b: 240,
    bbox_delta_mm: [0, 0, 0],
    frontal_area_a_m2: 0.16,
    frontal_area_b_m2: 0.16,
    frontal_area_delta_pct: 0,
    volume_a_cm3: 400,
    volume_b_cm3: 410,
    volume_delta_pct: 2.5,
    watertight_a: true,
    watertight_b: true,
    watertight_regression: false,
    max_dev_mm: 1.5,
    p95_dev_mm: 1.1,
    mean_dev_mm: 0.4,
  };
}

export function reviewStatus(): RepoStatusPayload {
  return {
    repo_root: "/mock/wing",
    status: {
      branch: "topic",
      head_snapshot: HEAD_SHA,
      staged: [],
      modified: [],
      deleted: [],
      untracked: [],
      lazy_unhydrated: [],
      locks: [],
      conflicts: [],
    },
    branches: branches(),
    pipeline: null,
  };
}

export function reviewSnapshots(): SnapshotsPayload {
  return {
    branch: "topic",
    branches: branches(),
    snapshots: [
      {
        id: HEAD_SHA,
        parents: [BASE_SHA],
        timestamp: TIMESTAMP,
        author: "Ada <ada@example.com>",
        actor_type: "human",
        message: "Refine flap geometry",
        tags: [],
        gate_summary: EMPTY_GATES,
        derivation_count: 0,
      },
      {
        id: BASE_SHA,
        parents: [],
        timestamp: TIMESTAMP,
        author: "Ada <ada@example.com>",
        actor_type: "human",
        message: "Initial wing",
        tags: [],
        gate_summary: EMPTY_GATES,
        derivation_count: 0,
      },
    ],
  };
}

export function reviewDiff(meshPaths: string[] = [PRIMARY_MESH]): EnrichedDiffPayload {
  return {
    base_rev: "main",
    head_rev: "topic",
    base_snapshot: snapshotRecord(BASE_SHA, "1".repeat(64), [], "Initial wing"),
    head_snapshot: snapshotRecord(HEAD_SHA, "2".repeat(64), [BASE_SHA], "Refine flap geometry"),
    mesh_paths: meshPaths,
    files: meshPaths.map((path) => ({
      path,
      status: "modified",
      kind: "mesh",
      mesh_diff: meshDiff(),
    })),
    gates: [],
    gate_summary: EMPTY_GATES,
  };
}

export interface MockRepoOptions {
  status?: RepoStatusPayload;
  snapshots?: SnapshotsPayload;
  diff?: EnrichedDiffPayload;
  reportMarkdown?: string;
  handleOperation?: (route: Route, url: URL, operation: string) => Promise<boolean> | boolean;
}

export async function mockRepoRoutes(page: Page, options: MockRepoOptions = {}) {
  test.skip(
    Boolean(process.env.TALOS_E2E_URL || process.env.TALOS_STANDALONE_E2E_URL),
    "These tests replace the server with recorded responses.",
  );
  const answers: Record<string, unknown> = {
    "/api/health": { ok: true },
    "/api/auth/providers": { providers: [] },
    "/api/session": { user: { username: "ada", admin: true }, mode: "server" },
    "/api/projects": { projects: [{ id: "wing", name: "wing", role: "read" }], default: "wing", mode: "server" },
    "/api/plugins": { plugins: [], templates: [] },
    "/api/repos/wing/status": options.status ?? reviewStatus(),
    "/api/repos/wing/snapshots": options.snapshots ?? reviewSnapshots(),
    "/api/repos/wing/diff": options.diff ?? reviewDiff(),
  };
  await page.route(/\/wing\/(blob|compare)\/.*$/, async (route) => {
    if (route.request().resourceType() !== "document") return route.fallback();
    const response = await route.fetch({ url: new URL("/", route.request().url()).href });
    return route.fulfill({ response, body: (await response.text()).replace("<head>", '<head><base href="/" />') });
  });
  await page.route("**/api/**", async (route) => {
    const url = new URL(route.request().url());
    const prefix = "/api/repos/wing/";
    if (url.pathname.startsWith(prefix) && options.handleOperation) {
      const operation = url.pathname.slice(prefix.length);
      if (await options.handleOperation(route, url, operation)) return;
    }
    if (url.pathname === "/api/repos/wing/report") {
      return route.fulfill({
        contentType: "text/markdown",
        body: options.reportMarkdown ?? "## Geometry review\n\nMocked review report.",
      });
    }
    return url.pathname in answers
      ? route.fulfill({ json: answers[url.pathname] })
      : route.fulfill({ status: 404, json: { detail: "Not recorded." } });
  });
}
