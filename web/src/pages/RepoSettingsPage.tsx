import React, { useCallback, useEffect, useState, type FormEvent } from "react";
import { useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { ErrorState, LoadingState } from "../components/ui/StatusMessage";
import { useConfirm } from "../components/ui/Dialog";
import { useAsyncAction } from "../core/useAsyncAction";
import { useResource } from "../core/useResource";

interface Member {
  username: string;
  role: string;
}

interface CollabPolicy {
  auto_ci_on_pr: boolean;
  auto_ci_on_push: boolean;
  auto_ci_profile: string;
  require_passing_gates: boolean;
  required_approvals: number;
}

interface WebhookItem {
  id: string;
  url: string;
  provider: "generic" | "discord" | "slack";
  events: string[];
  enabled: boolean;
  has_secret: boolean;
  created_at: string;
}

interface StorageStats {
  cas_chunks_bytes: number;
  cas_objects_bytes: number;
  cad_cache_bytes: number;
  run_logs_bytes: number;
  total_bytes: number;
  gc_dry_run: {
    chunks_removed: number;
    objects_removed: number;
    bytes_reclaimed: number;
  };
}

interface MeshSettings {
  gpu: boolean | null;
  machine_gpu: boolean;
  backend: "cuda" | "vulkan" | null;
  machine_backend: "cuda" | "vulkan";
  ugrid: boolean;
  polymesh_delta: boolean;
}

function MeshSettingsForm({ repo }: { repo: string }) {
  const { client } = useSession();
  const load = useCallback(async () => {
    if (!client.repoData) throw new Error("Mesh settings unavailable");
    return client.repoData<MeshSettings>(repo, "settings/compute");
  }, [client, repo]);
  const { data, error } = useResource(load);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const [saved, setSaved] = useState(false);

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || !client.mutate) return;
    const fields = new FormData(event.currentTarget);
    const gpu = fields.get("gpu");
    const backend = fields.get("backend");
    setBusy(true);
    setFailure("");
    setSaved(false);
    try {
      await client.mutate(repo, "settings/compute", {
        gpu: gpu === "inherit" ? null : gpu === "true",
        backend: backend === "inherit" ? null : backend,
        ugrid: fields.has("ugrid"),
        polymesh_delta: fields.has("polymesh_delta"),
      }, "PUT");
      setSaved(true);
    } catch (err) {
      setFailure(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="section-panel account-form">
      <h2>Mesh processing</h2>
      {error ? <p className="form-error" role="alert">{error}</p> : !data ? (
        <p role="status">Loading mesh settings…</p>
      ) : (
        <form className="account-form" onSubmit={save} onChange={() => setSaved(false)}>
          <label className="form-field">
            <span>Hardware for adding and restoring meshes</span>
            <select
              name="gpu"
              className="ref-select form-select"
              defaultValue={data.gpu === null ? "inherit" : String(data.gpu)}
              disabled={busy}
            >
              <option value="inherit">Machine default ({data.machine_gpu ? "GPU if available" : "CPU only"})</option>
              <option value="true">Use GPU when available</option>
              <option value="false">CPU only</option>
            </select>
          </label>
          <label className="form-field">
            <span>GPU backend</span>
            <select
              name="backend"
              className="ref-select form-select"
              defaultValue={data.backend ?? "inherit"}
              aria-describedby="mesh-gpu-backend-help"
              disabled={busy}
            >
              <option value="inherit">
                Machine default ({data.machine_backend === "vulkan" ? "Vulkan" : "CUDA"})
              </option>
              <option value="cuda">CUDA</option>
              <option value="vulkan">Vulkan</option>
            </select>
          </label>
          <p className="gh-page-subtitle" id="mesh-gpu-backend-help">
            When GPU use is enabled, CUDA supports UGRID and OpenFOAM polyMesh, and Vulkan supports UGRID.
            Both can use optional binary STL ranking plugins. If the selected backend or plugin is unavailable,
            or the operation is unsupported, Talos uses the CPU.
          </p>
          <p className="gh-page-subtitle">
            Choose which formats to optimize for new revisions.
          </p>
          <label className="form-checkbox">
            <input type="checkbox" name="ugrid" defaultChecked={data.ugrid} disabled={busy} />
            <span>Compress binary UGRID meshes</span>
          </label>
          <label className="form-checkbox">
            <input type="checkbox" name="polymesh_delta" defaultChecked={data.polymesh_delta} disabled={busy} />
            <span>Store OpenFOAM polyMesh changes relative to a compatible base</span>
          </label>
          <div className="inline-actions">
            <button type="submit" className="btn btn-primary" disabled={busy || !client.mutate}>
              {busy ? "Saving…" : "Save mesh settings"}
            </button>
            {saved && <span role="status">Mesh settings saved.</span>}
          </div>
          {failure && <p className="form-error" role="alert">{failure}</p>}
        </form>
      )}
    </section>
  );
}

function fmtBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export const RepoSettingsPage: React.FC = () => {
  const { client, mode } = useSession();
  const { repo, project, isRepoAdmin } = useRepo();
  const [tick, setTick] = useState(0);
  const { busy, error, notice, setError, setNotice, run } = useAsyncAction();

  const membersPath = `repos/${encodeURIComponent(repo)}/members`;
  const loadMembers = useCallback(async () => {
    if (!client.account) throw new Error("Member management is only available in server mode.");
    return client.account<{ members: Member[] }>(membersPath);
  }, [client, membersPath, tick]);
  const membersRes = useResource(mode === "server" && isRepoAdmin ? loadMembers : null);

  const loadPolicy = useCallback(async () => {
    if (!client.repoData) throw new Error("Policy unavailable");
    return client.repoData<{ policy: CollabPolicy }>(repo, "settings/collab");
  }, [client, repo, tick]);
  const policyRes = useResource(isRepoAdmin ? loadPolicy : null);

  const loadWebhooks = useCallback(async () => {
    if (!client.repoData) throw new Error("Webhooks unavailable");
    return client.repoData<{ webhooks: WebhookItem[] }>(repo, "webhooks");
  }, [client, repo, tick]);
  const webhooksRes = useResource(isRepoAdmin ? loadWebhooks : null);

  const loadStorage = useCallback(async () => {
    if (!client.repoData) throw new Error("Storage unavailable");
    return client.repoData<StorageStats>(repo, "storage");
  }, [client, repo, tick]);
  const storageRes = useResource(isRepoAdmin ? loadStorage : null);

  const [policyDraft, setPolicyDraft] = useState<CollabPolicy>({
    auto_ci_on_pr: true,
    auto_ci_on_push: false,
    auto_ci_profile: "fast",
    require_passing_gates: false,
    required_approvals: 0,
  });

  useEffect(() => {
    if (policyRes.data?.policy) {
      setPolicyDraft(policyRes.data.policy);
    }
  }, [policyRes.data]);

  const [whUrl, setWhUrl] = useState("");
  const [whProvider, setWhProvider] = useState<"generic" | "discord" | "slack">("discord");
  const [whSecret, setWhSecret] = useState("");

  async function handleMemberUpdate(path: string, method: string, body?: unknown) {
    if (!client.account || busy) return;
    await run(async () => {
      await client.account!(path, body, method);
      setTick((t) => t + 1);
    }, { notice: "Project membership updated." });
  }

  async function handleSavePolicy(event: FormEvent) {
    event.preventDefault();
    if (!client.mutate || busy) return;
    await run(async () => {
      await client.mutate!(repo, "settings/collab", policyDraft, "PUT");
      setTick((t) => t + 1);
    }, { notice: "Pull request & CI policy saved." });
  }

  async function handleAddWebhook(event: FormEvent) {
    event.preventDefault();
    if (!client.mutate || busy || !whUrl.trim()) return;
    await run(async () => {
      await client.mutate!(repo, "webhooks", {
        url: whUrl.trim(),
        provider: whProvider,
        secret: whSecret,
      });
      setWhUrl("");
      setWhSecret("");
      setTick((t) => t + 1);
    }, { notice: "Webhook added." });
  }

  async function handleDeleteWebhook(id: string) {
    if (!client.mutate || busy) return;
    await run(async () => {
      await client.mutate!(repo, `webhooks/${encodeURIComponent(id)}`, undefined, "DELETE");
      setTick((t) => t + 1);
    }, { notice: "Webhook removed." });
  }

  async function handleTestWebhook(id: string) {
    if (!client.mutate || busy) return;
    await run(async () => {
      const res = await client.mutate!<{ delivery: { ok: boolean; status_code: number | null; error: string | null } }>(
        repo,
        `webhooks/${encodeURIComponent(id)}/test`,
        {},
      );
      if (res.delivery.ok) {
        setNotice(`Test ping delivered (HTTP ${res.delivery.status_code}).`);
      } else {
        setError(`Test ping failed: ${res.delivery.error || `HTTP ${res.delivery.status_code}`}`);
      }
    });
  }

  const confirm = useConfirm();
  async function handleRunGc(pruneRuns: boolean, immediate = false) {
    if (!client.mutate || busy) return;
    if (immediate && !await confirm({ title: "Prune recovery history",
      message: "Permanently remove unreachable revisions before their recovery window expires?",
      danger: true, confirmLabel: "Prune now" })) return;
    await run(async () => {
      const res = await client.mutate!<{
        gc: { chunks_removed: number; objects_removed: number; bytes_reclaimed: number };
        pruned_runs?: number;
      }>(repo, "gc", { dry_run: false, prune_runs: pruneRuns, prune_now: immediate, confirmed: immediate });
      setTick((t) => t + 1);
      setNotice(
        `GC reclaimed ${fmtBytes(res.gc.bytes_reclaimed)} (${res.gc.chunks_removed} chunks, ${res.gc.objects_removed} objects` +
          (res.pruned_runs ? `, pruned ${res.pruned_runs} old runs` : "") +
          ").",
      );
    });
  }

  if (!isRepoAdmin) {
    return (
      <div className="page-container gh-page">
        <ErrorState
          title="Settings unavailable"
          message="Project settings require project administrator access."
        />
      </div>
    );
  }

  return (
    <div className="page-container gh-page gh-page-narrow">
      <div className="gh-page-head">
        <div>
          <h1 className="gh-page-title">Project settings</h1>
          <p className="gh-page-subtitle">
            Manage mesh processing, pull requests, webhooks and storage for {project?.name ?? repo}.
          </p>
        </div>
      </div>

      {(error || membersRes.error) && (
        <p className="form-error" role="alert">{error || membersRes.error}</p>
      )}
      {notice && <p className="form-notice" role="status">{notice}</p>}

      <MeshSettingsForm key={repo} repo={repo} />

      <section className="section-panel account-form">
        <h2>Pull Request &amp; Auto-CI Policy</h2>
        <form className="account-form" onSubmit={(e) => void handleSavePolicy(e)}>
          <label className="form-checkbox">
            <input
              type="checkbox"
              checked={policyDraft.auto_ci_on_pr}
              disabled={busy}
              onChange={(e) => setPolicyDraft((p) => ({ ...p, auto_ci_on_pr: e.target.checked }))}
            />
            <span>Auto-trigger CI pipeline when a Pull Request is opened or updated</span>
          </label>
          <label className="form-checkbox">
            <input
              type="checkbox"
              checked={policyDraft.auto_ci_on_push}
              disabled={busy}
              onChange={(e) => setPolicyDraft((p) => ({ ...p, auto_ci_on_push: e.target.checked }))}
            />
            <span>Auto-trigger CI pipeline on every branch push/upload</span>
          </label>
          <label className="form-checkbox">
            <input
              type="checkbox"
              checked={policyDraft.require_passing_gates}
              disabled={busy}
              onChange={(e) => setPolicyDraft((p) => ({ ...p, require_passing_gates: e.target.checked }))}
            />
            <span>Require passing CI gates before merging Pull Requests</span>
          </label>
          <div className="upload-stl-options">
            <label className="form-field">
              <span>Auto-CI profile</span>
              <input
                type="text"
                value={policyDraft.auto_ci_profile}
                disabled={busy}
                onChange={(e) => setPolicyDraft((p) => ({ ...p, auto_ci_profile: e.target.value }))}
              />
            </label>
            <label className="form-field">
              <span>Required approvals</span>
              <input
                type="number"
                min={0}
                max={20}
                value={policyDraft.required_approvals}
                disabled={busy}
                onChange={(e) => setPolicyDraft((p) => ({ ...p, required_approvals: Number(e.target.value) || 0 }))}
              />
            </label>
          </div>
          <div className="inline-actions">
            <button type="submit" className="btn btn-primary" disabled={busy}>
              Save policy
            </button>
          </div>
        </form>
      </section>

      <section className="section-panel account-form">
        <h2>Webhooks (Discord / Slack / JSON)</h2>
        {webhooksRes.data?.webhooks.map((wh) => (
          <div className="account-row" key={wh.id}>
            <div>
              <span className="pill">{wh.provider}</span>{" "}
              <span className="mono">{wh.url}</span>
            </div>
            <div className="inline-actions">
              <button
                type="button"
                className="btn btn-sm"
                disabled={busy}
                onClick={() => void handleTestWebhook(wh.id)}
              >
                Ping
              </button>
              <button
                type="button"
                className="btn btn-sm btn-danger"
                disabled={busy}
                onClick={() => void handleDeleteWebhook(wh.id)}
              >
                Delete
              </button>
            </div>
          </div>
        ))}
        {webhooksRes.data && webhooksRes.data.webhooks.length === 0 && (
          <p className="muted">No webhooks configured yet.</p>
        )}

        <form className="account-form" onSubmit={(e) => void handleAddWebhook(e)}>
          <div className="upload-stl-options">
            <label className="form-field">
              <span>Provider</span>
              <select
                className="ref-select form-select"
                value={whProvider}
                disabled={busy}
                onChange={(e) => setWhProvider(e.target.value as "generic" | "discord" | "slack")}
              >
                <option value="discord">Discord</option>
                <option value="slack">Slack</option>
                <option value="generic">Generic JSON (HMAC-SHA256)</option>
              </select>
            </label>
            <label className="form-field">
              <span>Signing secret (optional)</span>
              <input
                type="password"
                value={whSecret}
                placeholder="Used for X-Talos-Signature-256"
                disabled={busy}
                onChange={(e) => setWhSecret(e.target.value)}
              />
            </label>
          </div>
          <label className="form-field">
            <span>Webhook URL</span>
            <input
              type="url"
              value={whUrl}
              placeholder="https://discord.com/api/webhooks/..."
              disabled={busy}
              onChange={(e) => setWhUrl(e.target.value)}
              required
            />
          </label>
          <div className="inline-actions">
            <button type="submit" className="btn btn-primary" disabled={busy || !whUrl.trim()}>
              Add webhook
            </button>
          </div>
        </form>
      </section>

      {storageRes.data && (
        <section className="section-panel account-form">
          <h2>Storage &amp; Garbage Collection</h2>
          <div className="kv-list">
            <div className="kv-row">
              <span className="kv-key">CAS chunks</span>
              <span className="kv-val mono">{fmtBytes(storageRes.data.cas_chunks_bytes)}</span>
            </div>
            <div className="kv-row">
              <span className="kv-key">CAS objects</span>
              <span className="kv-val mono">{fmtBytes(storageRes.data.cas_objects_bytes)}</span>
            </div>
            <div className="kv-row">
              <span className="kv-key">STEP CAD cache</span>
              <span className="kv-val mono">{fmtBytes(storageRes.data.cad_cache_bytes)}</span>
            </div>
            <div className="kv-row">
              <span className="kv-key">Run logs</span>
              <span className="kv-val mono">{fmtBytes(storageRes.data.run_logs_bytes)}</span>
            </div>
            <div className="kv-row">
              <span className="kv-key">Reclaimable (GC dry run)</span>
              <span className="kv-val mono">
                {fmtBytes(storageRes.data.gc_dry_run.bytes_reclaimed)} ({storageRes.data.gc_dry_run.chunks_removed} chunks)
              </span>
            </div>
          </div>
          <div className="inline-actions">
            <button type="button" className="btn" disabled={busy} onClick={() => void handleRunGc(false)}>
              Run CAS GC
            </button>
            <button type="button" className="btn" disabled={busy} onClick={() => void handleRunGc(false,true)}>
              Prune now
            </button>
            <button type="button" className="btn btn-primary" disabled={busy} onClick={() => void handleRunGc(true)}>
              Run GC &amp; prune old run logs
            </button>
          </div>
        </section>
      )}

      {mode === "server" && (
        <section className="section-panel account-form">
          <h2>Project members</h2>
          {membersRes.loading && !membersRes.data && <LoadingState message="Loading members…" />}
          {membersRes.data?.members.map((member) => (
            <div className="account-row" key={member.username}>
              <span>
                <strong>{member.username}</strong> · <span className="pill">{member.role}</span>
              </span>
              <button
                type="button"
                className="btn btn-sm"
                disabled={busy}
                onClick={() =>
                  void handleMemberUpdate(
                    `${membersPath}?username=${encodeURIComponent(member.username)}`,
                    "DELETE",
                  )
                }
              >
                Remove
              </button>
            </div>
          ))}
          {membersRes.data && membersRes.data.members.length === 0 && (
            <p className="muted">No explicit project members yet. Server admins always have access.</p>
          )}

          <form
            className="account-row"
            onSubmit={(event: FormEvent<HTMLFormElement>) => {
              event.preventDefault();
              const form = new FormData(event.currentTarget);
              event.currentTarget.reset();
              void handleMemberUpdate(membersPath, "PUT", {
                username: form.get("username"),
                role: form.get("role"),
              });
            }}
          >
            <label>
              Member username
              <input name="username" required disabled={busy} />
            </label>
            <label>
              Role
              <select name="role" className="ref-select" disabled={busy}>
                <option value="read">read</option>
                <option value="write">write</option>
                <option value="admin">admin</option>
              </select>
            </label>
            <button type="submit" className="btn btn-primary" disabled={busy}>
              Set role
            </button>
          </form>
        </section>
      )}
    </div>
  );
};
