import { describe, expect, it } from "vitest";
import {
  humanizeCircuit,
  humanizeGateSeverity,
  humanizeGateStatus,
  humanizeIdentifier,
  humanizeKeyPath,
  humanizeProfile,
  humanizeSentence,
} from "./formatLabel";

describe("formatLabel helpers", () => {
  it("humanizes known gates, aero metrics, and unit suffixes without underscores", () => {
    expect(humanizeIdentifier("geometry_watertight")).toBe("Watertight geometry");
    expect(humanizeIdentifier("legality_box_compliant")).toBe("Legality box compliance");
    expect(humanizeIdentifier("solver_converged")).toBe("Solver convergence");
    expect(humanizeIdentifier("aero_balance_window")).toBe("Aero balance window");
    expect(humanizeIdentifier("cd")).toBe("Drag coefficient (CD)");
    expect(humanizeIdentifier("cd", { compact: true })).toBe("CD");
    expect(humanizeIdentifier("cl")).toBe("Lift coefficient (CL)");
    expect(humanizeIdentifier("cd_grid")).toBe("Drag map (CD grid)");
    expect(humanizeIdentifier("cl_grid")).toBe("Lift map (CL grid)");
    expect(humanizeIdentifier("surface_area_mm2")).toBe("Surface area (mm²)");
    expect(humanizeIdentifier("custom_endplate_height_mm")).toBe("Custom endplate height (mm)");
    expect(humanizeIdentifier("max_yaw_deg")).toBe("Max yaw (°)");
  });

  it("humanizes dot-separated key paths cleanly", () => {
    expect(humanizeKeyPath("flap.aoa_deg")).toBe("Flap · Angle of attack (°)");
    expect(humanizeKeyPath("flap.aoa_deg", { compact: true })).toBe("Flap · AoA (°)");
    expect(humanizeKeyPath("circuits.monaco.lap_time_s")).toBe("Circuits · Monaco · Lap time (s)");
    expect(humanizeKeyPath("$")).toBe("Root");
  });

  it("translates gate severity and status unambiguously", () => {
    expect(humanizeGateSeverity("fail")).toBe("Blocking");
    expect(humanizeGateSeverity("warn")).toBe("Advisory");
    expect(humanizeGateStatus("pass")).toBe("Passed");
    expect(humanizeGateStatus("warn")).toBe("Warning");
    expect(humanizeGateStatus("fail")).toBe("Failed");
    expect(humanizeSentence("assertion satisfied")).toBe("Assertion satisfied");
    expect(humanizeSentence("vs main: delta.fsae_accel_75m_lap_time_s=+0.0004")).toBe(
      "Vs main: FSAE accel 75m lap time (s) +0.0004",
    );
  });

  it("formats circuits and regulation profiles cleanly", () => {
    expect(humanizeCircuit("fsae_autocross")).toBe("FSAE Autocross");
    expect(humanizeCircuit("monza")).toBe("Monza");
    expect(humanizeProfile("f1-2026")).toBe("F1 2026");
    expect(humanizeProfile("mesh-cells-v1")).toBe("Mesh Cells v1");
  });
});
