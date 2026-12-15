import { describe, expect, it } from "vitest";
import { extractTelemetrySeries } from "./ConvergenceCharts";
import { scalarFieldToRgb } from "../cad/three/meshGeometry";

describe("P1 CFD convergence telemetry & field colormaps", () => {
  it("extracts sorted residual and force coefficient series from run events", () => {
    const { residuals, forces } = extractTelemetrySeries([
      { type: "log", meta: {} },
      {
        type: "telemetry",
        meta: {
          iteration: 10,
          residuals: { p: 0.05, Ux: 0.01 },
          forces: { iteration: 10, cl: -1.2, cd: 0.4, l_over_d: 3.0 },
        },
      },
      {
        type: "telemetry",
        meta: {
          iteration: 5,
          residuals: { p: 0.25, Ux: 0.1 },
        },
      },
      {
        type: "telemetry",
        meta: {
          iteration: 10,
          residuals: { k: 0.02 },
        },
      },
    ]);

    expect(residuals).toHaveLength(2);
    expect(residuals[0].iteration).toBe(5);
    expect(residuals[1].iteration).toBe(10);
    expect(residuals[1].p).toBe(0.05);
    expect(residuals[1].k).toBe(0.02);

    expect(forces).toHaveLength(1);
    expect(forces[0].cl).toBe(-1.2);
    expect(forces[0].l_over_d).toBe(3.0);
  });

  it("maps scalar field values across diverging and viridis colormaps", () => {
    const low = scalarFieldToRgb(0, "diverging");
    const mid = scalarFieldToRgb(0.5, "diverging");
    const high = scalarFieldToRgb(1, "diverging");
    expect(low[2]).toBeGreaterThan(low[0]); // blue
    expect(mid[0]).toBeGreaterThan(0.9); // near white
    expect(high[0]).toBeGreaterThan(high[2]); // red

    const vLow = scalarFieldToRgb(0, "viridis");
    const vHigh = scalarFieldToRgb(1, "viridis");
    expect(vHigh[0]).toBeGreaterThan(vLow[0]);
    expect(vHigh[1]).toBeGreaterThan(vLow[1]);
  });
});
