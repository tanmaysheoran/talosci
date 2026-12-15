import { useCallback, useEffect, useRef, useState, type CSSProperties } from "react";
import { LapCharts } from "../../components/charts/LapCharts";
import type { ApiClient } from "../../core/api";
import { humanizeCircuit } from "../../core/formatLabel";
import type { Comparison } from "../../core/registry";
import { useResource } from "../../core/useResource";
import type { TraceDiffPoint } from "../../types";
import { advanceClock, sampleTrace } from "./trace";
import "./ReplayViewer.css";

const SPEEDS = [0.25, 0.5, 1, 2, 4, 8];
const CIRCUIT_NAMES: Record<string, string> = {
  monza: "Monza",
  spa: "Spa-Francorchamps",
  monaco: "Monaco",
  fsae_autocross: "FSAE Autocross",
  fsae_endurance: "FSAE Endurance",
  fsae_skidpad: "FSAE Skidpad",
  fsae_accel_75m: "FSAE 75 m Acceleration",
};

function Playback({ circuit, trace }: { circuit: string; trace: TraceDiffPoint[] }) {
  const last = trace[trace.length - 1];
  const duration = Math.max(last.base_time_s, last.head_time_s);
  const [playing, setPlaying] = useState(false);
  const [speed, setSpeed] = useState(1);
  const [elapsed, setElapsed] = useState(0);
  const clock = useRef(0);
  const publishClock = (time: number) => {
    clock.current = time;
    setElapsed(time);
  };

  useEffect(() => {
    if (!playing) return;
    let frame: number;
    let previous: number | null = null;
    function tick(now: number) {
      const next = advanceClock(clock.current, previous === null ? 0 : now - previous, speed, duration);
      publishClock(next);
      previous = now;
      if (next < duration) frame = requestAnimationFrame(tick);
      else setPlaying(false);
    }
    const pauseWhenHidden = () => { if (document.hidden) setPlaying(false); };
    document.addEventListener("visibilitychange", pauseWhenHidden);
    frame = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(frame);
      document.removeEventListener("visibilitychange", pauseWhenHidden);
    };
  }, [duration, playing, speed]);

  const base = sampleTrace(trace, elapsed, "base")!;
  const head = sampleTrace(trace, elapsed, "head")!;
  const gap = head.head_time_s - head.base_time_s;
  const playLabel = playing ? "Pause" : elapsed >= duration ? "Replay" : "Play";

  return (
    <>
      <div className="replay-transport">
        <div className="replay-actions">
          <button type="button" className="btn btn-primary replay-play" onClick={() => {
            if (!playing && clock.current >= duration) publishClock(0);
            setPlaying(!playing);
          }}>
            <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true" fill="currentColor">
              {playing ? <path d="M4 3h3v10H4zm5 0h3v10H9z" /> : <path d="M5 3v10l8-5z" />}
            </svg>
            {playLabel}
          </button>
          <button type="button" className="btn btn-icon" title="Return to start" aria-label="Return to start"
            disabled={!playing && elapsed === 0} onClick={() => { setPlaying(false); publishClock(0); }}>
            <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true" fill="none" stroke="currentColor">
              <path d="M3.5 3.5v9m8.5-8.5-6 4 6 4Z" strokeWidth="1.4" strokeLinejoin="round" />
            </svg>
          </button>
        </div>
        <div className="replay-scrubber">
          <input type="range" aria-label="Replay position" min={0} max={duration} step={0.001}
            value={elapsed} aria-valuetext={`${elapsed.toFixed(2)} seconds`}
            style={{ "--replay-progress": `${100 * elapsed / Math.max(duration, 0.001)}%` } as CSSProperties}
            onChange={(event) => publishClock(event.target.valueAsNumber)} />
          <span className="mono replay-clock" data-testid="replay-clock">{elapsed.toFixed(2)} / {duration.toFixed(2)} s</span>
        </div>
        <label className="replay-speed">
          <span>Speed</span>
          <select className="ref-select" aria-label="Playback speed" value={speed}
            onChange={(event) => setSpeed(Number(event.target.value))}>
            {SPEEDS.map((value) => <option key={value} value={value}>{value}×</option>)}
          </select>
        </label>
        <div className="replay-gap">
          <span>Gap at same distance</span>
          <strong className={`mono ${gap < 0 ? "delta-good" : gap > 0 ? "delta-bad" : ""}`}>
            {gap > 0 ? "+" : ""}{gap.toFixed(3)} s
          </strong>
        </div>
      </div>
      <LapCharts circuitName={circuit} trace={trace} cursor={head} baseCursor={base} />
    </>
  );
}

export interface ReplayViewerProps {
  client: ApiClient;
  repo: string;
  comparison: Comparison;
  version?: number;
}

export function ReplayViewer({ client, repo, comparison: { base, head }, version }: ReplayViewerProps) {
  const load = useCallback(() => client.diff(repo, base, head), [client, repo, base, head, version]);
  const { data, error, loading } = useResource(base && head ? load : null);
  const [selected, setSelected] = useState("");
  const circuits = Object.entries(data?.traces ?? {}).filter(([, trace]) => trace.length > 1).map(([name]) => name);
  const circuit = circuits.includes(selected) ? selected : circuits[0];
  return (
    <div className="replay-page">
      <section className="replay-panel" aria-label="Lap replay">
        <div className="replay-header">
          <div>
            <h1>Lap replay</h1>
            <div className="replay-refs">
              {base && <span title={base}><span className="replay-marker replay-marker--base" />{base}</span>}
              {head && <span title={head}><span className="replay-marker replay-marker--head" />{head}</span>}
            </div>
          </div>
          {circuit && <label className="replay-circuit">
            <span>Circuit</span>
            <select className="ref-select" aria-label="Replay circuit" value={circuit}
              onChange={(event) => setSelected(event.target.value)}>
              {circuits.map((name) => <option key={name} value={name}>{CIRCUIT_NAMES[name] ?? humanizeCircuit(name)}</option>)}
            </select>
          </label>}
        </div>
        {circuit && data ? (
          <Playback key={JSON.stringify([repo, base, head, circuit])} circuit={CIRCUIT_NAMES[circuit] ?? humanizeCircuit(circuit)} trace={data.traces[circuit]} />
        ) : <div className="replay-empty" role={error ? "alert" : "status"}>
          {error ?? (loading ? "Loading stored telemetry…" : "Select two snapshots with stored lap traces.")}
        </div>}
      </section>
    </div>
  );
}
