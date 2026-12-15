import React, { useEffect, useState, type FormEvent } from "react";
import { useNavigate } from "react-router";
import { runPath } from "../../app/paths";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { Dialog } from "../../components/ui/Dialog";

export interface CfdStudyDialogProps {
  open: boolean;
  kind: "stl_cfd" | "openfoam_case";
  rev: string;
  path: string;
  defaultUnits?: "auto" | "mm" | "cm" | "m" | "in";
  onClose: () => void;
}

export const CfdStudyDialog: React.FC<CfdStudyDialogProps> = ({
  open,
  kind,
  rev,
  path,
  defaultUnits = "auto",
  onClose,
}) => {
  const { client, session } = useSession();
  const { repo, refresh } = useRepo();
  const navigate = useNavigate();

  const dockerCap = session?.capabilities?.docker;
  const workersCap = session?.capabilities?.workers;
  const dockerReady = Boolean(
    (dockerCap?.enabled && dockerCap?.available) ||
      (workersCap && (workersCap.docker_online > 0 || workersCap.mode === "remote")),
  );
  const maxCpus = dockerCap?.max_cpus ?? 4;
  const maxMem = dockerCap?.max_memory_gb ?? 8;

  const [freestream, setFreestream] = useState("25");
  const [iterations, setIterations] = useState("200");
  const [cpus, setCpus] = useState(String(Math.min(2, maxCpus)));
  const [memoryGb, setMemoryGb] = useState(String(Math.min(4, maxMem)));
  const [stlUnits, setStlUnits] = useState<"auto" | "mm" | "cm" | "m" | "in">(defaultUnits);
  const [meshPreset, setMeshPreset] = useState<"coarse" | "standard" | "fine">("standard");
  const [domainMode, setDomainMode] = useState<"full" | "half_car_y0">("full");
  const [dryRun, setDryRun] = useState(!dockerReady);
  const [saveToBranch, setSaveToBranch] = useState(true);
  const [branchName, setBranchName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (open) {
      setStlUnits(defaultUnits);
      setDryRun(!dockerReady);
      setSaveToBranch(true);
      setBranchName("");
      setError("");
    }
  }, [open, defaultUnits, dockerReady]);

  async function handleSubmit(event: FormEvent) {
    event.preventDefault();
    if (!client.mutate || busy) return;
    setBusy(true);
    setError("");
    try {
      const payload = {
        rev,
        study: {
          kind,
          path,
          freestream_ms: Number(freestream) || 25,
          max_iterations: Number(iterations) || 200,
          cpus: Number(cpus) || 2,
          memory_gb: Number(memoryGb) || 4,
          n_procs: Number(cpus) || 1,
          stl_units: stlUnits,
          mesh_preset: meshPreset,
          domain_mode: domainMode,
          dry_run: dryRun,
        },
        commit: saveToBranch
          ? {
              branch: branchName.trim() || undefined,
            }
          : undefined,
      };
      const run = await client.mutate<{ id: string }>(repo, "studies", payload, "POST");
      refresh();
      onClose();
      void navigate(runPath(repo, run.id));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      open={open}
      title={kind === "stl_cfd" ? "Run CFD on this model" : "Run OpenFOAM case"}
      description={
        kind === "stl_cfd"
          ? `Generate a steady-RANS k-omega SST case for ${path} and stream live logs in Actions.`
          : `Execute the OpenFOAM case at ${path || repo} inside a hardened container.`
      }
      onClose={onClose}
    >
      <form className="account-form" onSubmit={(event) => void handleSubmit(event)}>
        {kind === "stl_cfd" && (
          <div className="upload-stl-options">
            <label className="form-field">
              <span>Freestream velocity (m/s)</span>
              <input
                type="number"
                step="0.5"
                min="1"
                max="300"
                value={freestream}
                disabled={busy}
                onChange={(e) => setFreestream(e.target.value)}
                required
              />
            </label>
            <label className="form-field">
              <span>Max iterations</span>
              <input
                type="number"
                step="10"
                min="10"
                max="10000"
                value={iterations}
                disabled={busy}
                onChange={(e) => setIterations(e.target.value)}
                required
              />
            </label>
          </div>
        )}

        <div className="upload-stl-options">
          <label className="form-field">
            <span>CPUs (max {maxCpus})</span>
            <input
              type="number"
              min="1"
              max={maxCpus}
              value={cpus}
              disabled={busy}
              onChange={(e) => setCpus(e.target.value)}
              required
            />
          </label>
          <label className="form-field">
            <span>Memory GB (max {maxMem})</span>
            <input
              type="number"
              min="1"
              max={maxMem}
              value={memoryGb}
              disabled={busy}
              onChange={(e) => setMemoryGb(e.target.value)}
              required
            />
          </label>
        </div>

        {kind === "stl_cfd" && (
          <>
            <div className="upload-stl-options">
              <label className="form-field">
                <span>Mesh preset</span>
                <select
                  className="ref-select form-select"
                  value={meshPreset}
                  disabled={busy}
                  onChange={(e) => setMeshPreset(e.target.value as "coarse" | "standard" | "fine")}
                >
                  <option value="coarse">Coarse (fast smoke / PR)</option>
                  <option value="standard">Standard (prism layers)</option>
                  <option value="fine">Fine (high-res wake)</option>
                </select>
              </label>
              <label className="form-field">
                <span>Domain symmetry</span>
                <select
                  className="ref-select form-select"
                  value={domainMode}
                  disabled={busy}
                  onChange={(e) => setDomainMode(e.target.value as "full" | "half_car_y0")}
                >
                  <option value="full">Full domain</option>
                  <option value="half_car_y0">Half-car symmetry (Y = 0)</option>
                </select>
              </label>
            </div>
            <label className="form-field">
              <span>STL units</span>
              <select
                className="ref-select form-select"
                value={stlUnits}
                disabled={busy}
                onChange={(e) => setStlUnits(e.target.value as "auto" | "mm" | "cm" | "m" | "in")}
              >
                <option value="auto">Auto-detect (&gt;10 → mm, else m)</option>
                <option value="mm">Millimeters (mm)</option>
                <option value="m">Meters (m)</option>
                <option value="cm">Centimeters (cm)</option>
                <option value="in">Inches (in)</option>
              </select>
            </label>
          </>
        )}

        <label className="form-checkbox">
          <input
            type="checkbox"
            checked={dryRun}
            disabled={busy || !dockerReady}
            onChange={(e) => setDryRun(e.target.checked)}
          />
          <span>Dry run (validate case generation without executing OpenFOAM)</span>
        </label>

        {!dockerReady && (
          <p className="upload-warning">
            {dockerCap?.reason || "Docker CFD workers are disabled on this server."} Only dry-run is available.
          </p>
        )}

        <label className="form-checkbox">
          <input
            type="checkbox"
            checked={saveToBranch}
            disabled={busy}
            onChange={(e) => setSaveToBranch(e.target.checked)}
          />
          <span>Save results to a new branch (keeps outputs safe from garbage collection)</span>
        </label>

        {saveToBranch && (
          <label className="form-field">
            <span>Branch name (optional — defaults to study/&lt;name&gt;-&lt;id&gt;)</span>
            <input
              type="text"
              value={branchName}
              placeholder="study/wing-cfd"
              disabled={busy}
              onChange={(e) => setBranchName(e.target.value)}
            />
          </label>
        )}

        {error && <p className="form-error" role="alert">{error}</p>}

        <div className="modal-actions">
          <button type="button" className="btn" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="submit" className="btn btn-primary" disabled={busy || (!dryRun && !dockerReady)}>
            {busy ? "Starting…" : dryRun ? "Start dry run" : "Start CFD study"}
          </button>
        </div>
      </form>
    </Dialog>
  );
};
