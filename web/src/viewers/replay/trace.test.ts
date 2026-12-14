import { describe, expect, it } from "vitest";
import type { TraceDiffPoint } from "../../types";
import { advanceClock, sampleTrace } from "./trace";

function point(distance: number, base: number, head: number): TraceDiffPoint {
  return {
    distance_m: distance, x_m: distance, y_m: -distance,
    base_speed_kmh: 80, head_speed_kmh: 90, delta_speed_kmh: 10,
    base_time_s: base, head_time_s: head, delta_time_s: head - base,
    base_ax_g: 0, base_ay_g: 0, head_ax_g: 0, head_ay_g: 0,
    base_downforce_n: 10, head_downforce_n: 12,
  };
}

describe("two-car replay", () => {
  const trace = [point(0, 0, 0), point(100, 2, 1), point(200, 4, 3)];

  it("interpolates each car's position from the same clock using its own timestamps", () => {
    expect(sampleTrace(trace, 1, "base")?.x_m).toBe(50);
    expect(sampleTrace(trace, 1, "head")?.x_m).toBe(100);
    expect(sampleTrace(trace, 2, "head")?.delta_time_s).toBe(-1);
  });

  it("clamps at both ends and uses the last point at a repeated timestamp", () => {
    expect(sampleTrace(trace, -1, "head")).toBe(trace[0]);
    expect(sampleTrace(trace, 10, "base")).toBe(trace[2]);
    expect(sampleTrace([], 0, "base")).toBeUndefined();
    expect(sampleTrace([point(0, 0, 0), point(1, 0, 0)], 0, "base")?.distance_m).toBe(1);
  });

  it("advances in seconds at the selected rate and stops at the finish", () => {
    expect(advanceClock(1, 500, 0.25, 3)).toBe(1.125);
    expect(advanceClock(1, 500, 8, 3)).toBe(3);
  });
});
