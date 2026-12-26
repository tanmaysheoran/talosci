import { describe, expect, it } from "vitest";
import type { Project, RunRecord } from "../../core/api";
import { sortRows } from "../../core/sorting";
import { filterRuns, PROJECT_SORT, projectColumns, PULL_SORT, RUN_SORT, runColumns } from "./columns";

const run = (id: string, over: Partial<RunRecord>): RunRecord => ({
  id, profile: "fast", state: "completed", rev: null, actor: "ana", ...over,
});

describe("list sorting", () => {
  it("defaults to the most recently updated or started first", () => {
    for (const sort of [PROJECT_SORT, PULL_SORT]) expect(sort).toEqual({ column: "updated", direction: "desc" });
    const projects: Project[] = [
      { id: "old", name: "old", updated_at: "2026-01-01T12:00:00+05:00" },
      { id: "never", name: "never" },
      { id: "new", name: "new", updated_at: "2026-01-01T09:00:00Z" },
    ];
    expect(sortRows(projects, PROJECT_SORT, projectColumns).map(({ id }) => id)).toEqual(["new", "old", "never"]);
    const runs = [
      run("a", { started_at: "2026-01-01T00:00:00Z" }),
      run("queued", { state: "queued", created_at: "2026-01-03T00:00:00Z" }),
      run("b", { started_at: "2026-01-02T00:00:00Z" }),
    ];
    expect(sortRows(runs, RUN_SORT, runColumns).map(({ id }) => id)).toEqual(["queued", "b", "a"]);
  });

  it("filters runs by state and text together", () => {
    const runs = [run("abc", { branch: "main" }), run("def", { state: "failed", actor: "bo" })];
    expect(filterRuns(runs, "failed", "").map(({ id }) => id)).toEqual(["def"]);
    expect(filterRuns(runs, "", "MAIN").map(({ id }) => id)).toEqual(["abc"]);
    expect(filterRuns(runs, "failed", "main")).toEqual([]);
  });
});
