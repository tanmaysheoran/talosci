import React, { useMemo } from "react";
import { GateStatus } from "../../components/diff/GateStatus";
import { MenuButton, useMenu } from "../../components/ui/Menu";
import { gateMenu } from "../../core/actions/reviewActions";
import { useCopy } from "../../core/copy";
import {
  humanizeGateSeverity,
  humanizeIdentifier,
  humanizeProfile,
  humanizeSentence,
  humanizeStage,
} from "../../core/formatLabel";
import type { GateEval, GeometryCheckReport, MeshGeomDiff } from "../../types";

export type RailTab = "gates" | "geometry";

export interface InspectorRailProps {
  railTab: RailTab;
  onSelectTab: (tab: RailTab) => void;
  gates: GateEval[];
  geometryCheck: GeometryCheckReport | null;
  activeMeshDiff: MeshGeomDiff | null;
}

const GATE_ORDER: Record<GateEval["status"], number> = {
  fail: 0,
  warn: 1,
  pass: 2,
  skipped: 3,
};

function GateRow({ gate: g }: { gate: GateEval }) {
  const menu = useMenu();
  const copy = useCopy();
  const actions = () => ({ label: g.name, items: gateMenu(g, copy) });

  return (
    <div
      className="gate-row"
      data-gate={g.name}
      onContextMenu={menu.contextMenuHandler(actions)}
    >
      <div className="gate-row-head">
        <span className="gate-name" title={g.name}>
          {humanizeIdentifier(g.name)}
        </span>
        <span className="gate-row-actions">
          <GateStatus status={g.status} />
          <MenuButton label={`Actions for ${g.name}`} build={actions} />
        </span>
      </div>
      {(g.stage || g.severity || g.compare_to) && (
        <div className="gate-meta">
          <span className="gate-meta-tags">
            {g.stage && <span>{humanizeStage(g.stage)}</span>}
            {g.severity && (
              <span
                className={`gate-severity gate-severity--${g.severity === "fail" ? "blocking" : "advisory"}`}
                title={
                  g.severity === "fail"
                    ? "Blocking gate — failure prevents merge"
                    : "Advisory gate — reports a warning"
                }
              >
                {humanizeGateSeverity(g.severity)}
              </span>
            )}
          </span>
          {g.compare_to && <span>vs {g.compare_to}</span>}
        </div>
      )}
      <div className="gate-expr">{g.expression}</div>
      <div className="gate-detail">{humanizeSentence(g.detail)}</div>
    </div>
  );
}

export const InspectorRail: React.FC<InspectorRailProps> = ({
  railTab,
  onSelectTab,
  gates,
  geometryCheck,
  activeMeshDiff,
}) => {
  const sortedGates = useMemo(() => {
    return gates
      .map((gate, index) => ({ gate, index }))
      .sort((a, b) => {
        const rankDiff = (GATE_ORDER[a.gate.status] ?? 4) - (GATE_ORDER[b.gate.status] ?? 4);
        return rankDiff !== 0 ? rankDiff : a.index - b.index;
      })
      .map((entry) => entry.gate);
  }, [gates]);

  const violations = geometryCheck?.violations ?? [];

  return (
    <>
      <div className="rail-tabs" role="tablist" aria-label="Inspector sections">
        <button
          type="button"
          role="tab"
          aria-selected={railTab === "gates"}
          className={`rail-tab ${railTab === "gates" ? "is-active" : ""}`}
          onClick={() => onSelectTab("gates")}
        >
          Gates
          <span className="rail-tab-count">{gates.length}</span>
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={railTab === "geometry"}
          className={`rail-tab ${railTab === "geometry" ? "is-active" : ""}`}
          onClick={() => onSelectTab("geometry")}
        >
          Geometry
        </button>
      </div>

      <div className="rail-scroll">
        {railTab === "gates" && (
          <div>
            {sortedGates.length === 0 ? (
              <div className="kv-row kv-row--muted">
                No gates configured in talos.yaml.
              </div>
            ) : (
              sortedGates.map((g) => <GateRow key={g.name} gate={g} />)
            )}
          </div>
        )}

        {railTab === "geometry" && (
          <div className="kv-list">
            <div className="kv-row">
              <span className="kv-key">Regulation box</span>
              <span className="kv-val">
                {!geometryCheck ? (
                  <span className="muted">Not checked</span>
                ) : violations.length === 0 ? (
                  <span className="delta-good">
                    {geometryCheck.regulation_profile
                      ? humanizeProfile(geometryCheck.regulation_profile)
                      : "Compliant"}{" "}
                    (0 violations)
                  </span>
                ) : (
                  <span className="delta-bad">{violations.length} violations</span>
                )}
              </span>
            </div>
            {activeMeshDiff && (
              <>
                <div className="kv-row">
                  <span className="kv-key">Storage codec</span>
                  <span className="kv-val" title={activeMeshDiff.encoding_b}>
                    {humanizeProfile(activeMeshDiff.encoding_b)}
                  </span>
                </div>
                <div className="kv-row">
                  <span className="kv-key">Watertight manifold</span>
                  <span className="kv-val">
                    <span className={activeMeshDiff.watertight_b ? "delta-good" : "delta-bad"}>
                      {activeMeshDiff.watertight_b ? "Valid" : "Open edges"}
                    </span>
                  </span>
                </div>
                <div className="kv-row">
                  <span className="kv-key">Triangles</span>
                  <span className="kv-val">
                    {activeMeshDiff.triangle_count_a.toLocaleString()} →{" "}
                    {activeMeshDiff.triangle_count_b.toLocaleString()}
                  </span>
                </div>
                <div className="kv-row">
                  <span className="kv-key">Frontal area</span>
                  <span className="kv-val">
                    {activeMeshDiff.frontal_area_b_m2.toFixed(4)} m²
                    {activeMeshDiff.frontal_area_delta_pct !== null &&
                      ` (${activeMeshDiff.frontal_area_delta_pct >= 0 ? "+" : ""}${activeMeshDiff.frontal_area_delta_pct.toFixed(2)}%)`}
                  </span>
                </div>
                <div className="kv-row">
                  <span className="kv-key">Spatial cells reused</span>
                  <span className="kv-val">
                    {activeMeshDiff.cells_reused}/{activeMeshDiff.cells_total_b} (
                    {(activeMeshDiff.cell_reuse_ratio * 100).toFixed(1)}%)
                  </span>
                </div>
                <div className="kv-row">
                  <span className="kv-key">Bounding box Δ</span>
                  <span className="kv-val">
                    {activeMeshDiff.bbox_delta_mm
                      .map((v, i) => `${["X", "Y", "Z"][i]} ${v >= 0 ? "+" : ""}${v.toFixed(1)}`)
                      .join(" · ")}{" "}
                    mm
                  </span>
                </div>
              </>
            )}
            {violations.map((v, i) => (
              <div key={i} className="kv-row kv-row--danger">
                {v}
              </div>
            ))}
          </div>
        )}
      </div>
    </>
  );
};
