import { humanizeGateStatus } from "../../core/formatLabel";
import type { GateEval, GateSummary } from "../../types";

export function GateStatus({ status, title }: { status: GateEval["status"] | "none"; title?: string }) {
  return (
    <span className={`gate-status gate-status-${status}`} title={title}>
      {humanizeGateStatus(status)}
    </span>
  );
}

export function GateSummaryStatus({ summary: { failed, warned, passed } }: { summary: GateSummary }) {
  return (
    <GateStatus
      status={failed ? "fail" : warned ? "warn" : passed ? "pass" : "none"}
      title={`${passed} passed, ${warned} warned, ${failed} failed`}
    />
  );
}
