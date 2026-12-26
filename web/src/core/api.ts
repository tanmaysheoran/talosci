import type {
  AuditPayload, DagPayload, EnrichedDiffPayload, PreviewMeshData, RepoStatusPayload,
  SnapshotsPayload, StaticDemoBundle,
} from "../types";
import { decodeBinaryPreview, MAX_PREVIEW_TRIANGLES } from "./binaryPreview";
import {
  boundedBody, decodeFormatReport, decodeFormatScene, GLB_LIMIT, previewJson, SNAPSHOT_ID,
  type FormatReport, type FormatScene,
} from "./formatPreview";
import type { PluginRegistry } from "./plugins";
import { LEGACY_LIMIT, PreviewLimitError, type PreviewLoad, type PreviewRequest } from "./previewTiers";
import { offsetHeaders } from "./timePreferences";

export interface ProjectSnapshotSummary {
  id: string;
  message: string;
  author: string;
  actor_type: string;
  timestamp: string;
  gate_summary: { passed: number; warned: number; failed: number };
}

export interface RunRecord {
  id: string;
  kind?: string;
  title?: string;
  profile: string;
  state: string;
  rev: string | null;
  branch?: string | null;
  actor: string;
  actor_type?: string;
  created_at?: string;
  started_at?: string | null;
  finished_at?: string | null;
  duration_seconds?: number | null;
  atr_units?: number | null;
  passed?: boolean | null;
  report?: Record<string, unknown> | null;
  error?: string | null;
  request?: Record<string, unknown> | null;
  config?: Record<string, unknown> | null;
  stages?: Record<string, Record<string, unknown>>;
}

export interface Project {
  id: string;
  name: string;
  path?: string;
  delete_token?: string;
  role?: "read" | "write" | "admin";
  description?: string;
  regulation_profile?: string | null;
  branch_count?: number;
  latest_snapshot?: ProjectSnapshotSummary | null;
  updated_at?: string | null;
  last_run?: RunRecord | null;
  error?: string;
}

export interface DockerCapability {
  enabled: boolean;
  available: boolean;
  reason?: string;
  images?: string[];
  default_image?: string;
  max_cpus?: number;
  max_memory_gb?: number;
}

export interface CadCapability {
  step_enabled: boolean;
  backend?: string | null;
  extensions?: string[];
  qualities?: string[];
  reason?: string;
}

export interface WorkersCapability {
  mode: "local" | "remote" | "hybrid";
  online: number;
  docker_online: number;
}

export interface AuthProviderInfo {
  id: string;
  name: string;
  login_url: string;
}

export interface AuthProvidersResponse {
  mode: string;
  password_enabled: boolean;
  providers: AuthProviderInfo[];
}

export interface Session {
  user: {
    username: string;
    admin: boolean;
    display_name?: string | null;
    email?: string | null;
  };
  mode: "local" | "server" | "standalone";
  capabilities?: {
    docker?: DockerCapability;
    cad?: CadCapability;
    workers?: WorkersCapability;
  };
}

export interface ProjectList {
  projects: Project[];
  default: string | null;
  mode: Session["mode"] | "demo";
}

export type ProjectAction =
  | { action: "remove" }
  | { action: "delete"; confirm_name: string; delete_token: string };

export interface ProjectActionResult {
  id: string;
  action: ProjectAction["action"];
}

export type ProjectTemplate = string;

export interface RunEvent {
  seq?: number;
  timestamp: string;
  level: string;
  type?: string;
  message: string;
  meta?: Record<string, unknown>;
}

export interface Tree {
  rev: string | null;
  entries: { path: string; artifact_id: string; mode?: string; size_bytes?: number | null }[];
}

export interface FileData {
  data: Blob;
  kind: string;
  rev: string;
}

export interface RunOptions {
  rev?: string;
  commitMessage?: string;
}

export type ReportFormat = "markdown" | "fsae_design";

export interface CreateProjectOptions {
  description?: string;
  regulationProfile?: string;
}

export interface ApiClient {
  readonly demoRefs?: { base: string; head: string };
  readonly pluginBase?: string;
  readonly reportFormats?: readonly ReportFormat[];
  plugins?(): Promise<PluginRegistry>;
  projects(summary?: boolean): Promise<ProjectList>;
  createProject?(name: string, template?: ProjectTemplate, options?: CreateProjectOptions): Promise<Project>;
  openProject(path: string): Promise<Project>;
  projectAction?(projectId: string, action: ProjectAction): Promise<ProjectActionResult>;
  status(repo: string): Promise<RepoStatusPayload>;
  snapshots(repo: string): Promise<SnapshotsPayload>;
  diff(repo: string, base: string, head: string): Promise<EnrichedDiffPayload>;
  meshPreview(
    repo: string,
    rev: string,
    path: string,
    side?: "base" | "head",
    extra?: Record<string, string>,
  ): Promise<PreviewMeshData | null>;
  meshPreviewDetail?(
    repo: string,
    rev: string,
    path: string,
    options: PreviewRequest & { extra?: Record<string, string>; signal?: AbortSignal },
  ): Promise<PreviewLoad | null>;
  dag(repo: string, rev: string): Promise<DagPayload>;
  audit(repo: string, actor?: string): Promise<AuditPayload>;
  report(repo: string, base: string, head: string, format: ReportFormat): Promise<string>;
  tree(repo: string, rev: string, options?: { sizes?: boolean }): Promise<Tree>;
  file(repo: string, rev: string, path: string): Promise<FileData>;
  formatReport?(repo: string, rev: string, path: string, signal: AbortSignal): Promise<FormatReport>;
  formatScene?(repo: string, report: FormatReport, signal: AbortSignal): Promise<FormatScene>;
  glb?(repo: string, snapshot: string, path: string, signal: AbortSignal): Promise<ArrayBuffer>;
  run(repo: string, profile: string, onEvent: (event: RunEvent) => void, signal: AbortSignal, options?: RunOptions): Promise<void>;
  startRun?(repo: string, profile: string, options?: RunOptions): Promise<RunRecord>;
  listRuns?(repo: string, query?: Record<string, string>): Promise<{ runs: RunRecord[] }>;
  getRun?(repo: string, runId: string): Promise<RunRecord>;
  cancelRun?(repo: string, runId: string): Promise<RunRecord>;
  getRunLog?(repo: string, runId: string): Promise<string>;
  streamRun?(
    repo: string,
    runId: string,
    onEvent: (event: RunEvent) => void,
    signal: AbortSignal,
    options?: { after?: number },
  ): Promise<void>;
  mutate?<T>(repo: string, path: string, body?: unknown, method?: string): Promise<T>;
  uploadForm?<T>(repo: string, path: string, form: FormData): Promise<T>;
  repoData?<T>(repo: string, path: string, query?: Record<string, string>): Promise<T>;
  account?<T>(path: string, body?: unknown, method?: string): Promise<T>;
  updateProfile?(profile: { display_name?: string | null; email?: string | null }): Promise<{ user: Session["user"] }>;
  fileUrl?(repo: string, rev: string, path: string): string;
}

export class HttpError extends Error {
  constructor(readonly status: number, detail: string) {
    super(detail);
  }
}

async function checked(response: Response): Promise<Response> {
  if (response.ok) return response;
  const message = await response.json().catch(() => null);
  throw new HttpError(response.status, typeof message?.detail === "string"
    ? message.detail : `Request failed (${response.status})`);
}

export function appRoot(): URL {
  if (typeof document !== "undefined" && document.baseURI) {
    return new URL("./", document.baseURI);
  }
  if (typeof window !== "undefined" && window.location?.href) {
    return new URL(import.meta.env.BASE_URL ?? "./", window.location.href);
  }
  return new URL("http://127.0.0.1/");
}

export function eventSeq(event: RunEvent): number | null {
  if (typeof event.seq === "number" && Number.isFinite(event.seq)) return event.seq;
  const metaSeq = event.meta?.seq;
  if (typeof metaSeq === "number" && Number.isFinite(metaSeq)) return metaSeq;
  return null;
}

export function createEventDeduper(initialLastSeq = -1): (event: RunEvent) => boolean {
  let lastSeq = initialLastSeq;
  return (event: RunEvent) => {
    const seq = eventSeq(event);
    if (seq === null) return true;
    if (seq <= lastSeq) return false;
    lastSeq = seq;
    return true;
  };
}

export class HttpApiClient implements ApiClient {
  readonly demoRefs = undefined;
  readonly pluginBase = "api/plugins/";
  constructor(private readonly base = appRoot()) {}

  private url(path: string, query?: Record<string, string>): URL {
    const url = new URL(path, this.base);
    if (query) url.search = new URLSearchParams(query).toString();
    return url;
  }

  private endpoint(repo: string, path: string) {
    return `api/repos/${encodeURIComponent(repo)}/${path}`;
  }

  async request(path: string, query?: Record<string, string>, init?: RequestInit) {
    return checked(await fetch(this.url(path, query), init));
  }

  async json<T>(path: string, query?: Record<string, string>, init?: RequestInit): Promise<T> {
    return (await this.request(path, query, init)).json();
  }

  async write<T>(path: string, body?: unknown, method = "POST"): Promise<T> {
    return this.json(path, undefined, {
      method,
      headers: { "Content-Type": "application/json", "X-Talos-Request": "1", ...offsetHeaders() },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  }

  projects = (summary = false) =>
    this.json<ProjectList>("api/projects", summary ? { summary: "1" } : undefined);
  plugins = () => this.json<PluginRegistry>("api/plugins");
  session = () => this.json<Session>("api/session");
  authProviders = () => this.json<AuthProvidersResponse>("api/auth/providers");
  authLoginUrl = (loginUrl: string) => this.url(loginUrl.replace(/^\/+/, "")).toString();
  login = (username: string, password: string) => this.write<Session>("api/session", { username, password });
  logout = () => this.write("api/session", undefined, "DELETE");
  account = <T,>(path: string, body?: unknown, method?: string) => method
    ? this.write<T>(`api/admin/${path}`, body, method)
    : this.json<T>(`api/admin/${path}`);
  updateProfile = (profile: { display_name?: string | null; email?: string | null }) =>
    this.write<{ user: Session["user"] }>("api/account/profile", profile, "PATCH");
  openProject = (path: string) => this.write<Project>("api/projects", { path });
  projectAction = (projectId: string, action: ProjectAction) =>
    this.write<ProjectActionResult>(`api/projects/${encodeURIComponent(projectId)}`, action, "DELETE");
  createProject = (name: string, template?: ProjectTemplate, options?: CreateProjectOptions) =>
    this.write<Project>("api/projects", {
      name,
      template,
      description: options?.description,
      regulation_profile: options?.regulationProfile,
    });
  mutate = <T,>(repo: string, path: string, body?: unknown, method?: string) =>
    this.write<T>(this.endpoint(repo, path), body, method);
  uploadForm = <T,>(repo: string, path: string, form: FormData) =>
    this.json<T>(this.endpoint(repo, path), undefined, {
      method: "POST",
      headers: { "X-Talos-Request": "1", ...offsetHeaders() },
      body: form,
    });
  repoData = <T,>(repo: string, path: string, query?: Record<string, string>) =>
    this.json<T>(this.endpoint(repo, path), query);
  fileUrl = (repo: string, rev: string, path: string) =>
    this.url(this.endpoint(repo, "file"), { rev, path }).toString();
  status = (repo: string) => this.json<RepoStatusPayload>(this.endpoint(repo, "status"));
  snapshots = (repo: string) => this.json<SnapshotsPayload>(this.endpoint(repo, "snapshots"));
  diff = (repo: string, base: string, head: string) =>
    this.json<EnrichedDiffPayload>(this.endpoint(repo, "diff"), { base, head });
  dag = (repo: string, rev: string) => this.json<DagPayload>(this.endpoint(repo, "dag"), { rev });
  audit = (repo: string, actor?: string) => this.json<AuditPayload>(
    this.endpoint(repo, "audit"), { limit: "120", ...(actor ? { actor_type: actor } : {}) },
  );
  report = async (repo: string, base: string, head: string, format: ReportFormat) =>
    (await this.request(this.endpoint(repo, "report"), { base, head, format })).text();
  tree = (repo: string, rev: string, { sizes = false }: { sizes?: boolean } = {}) => this.json<Tree>(
    this.endpoint(repo, "tree"), { rev, ...(sizes ? { sizes: "true" } : {}) }, { cache: "no-cache" },
  );

  async file(repo: string, rev: string, path: string): Promise<FileData> {
    const response = await this.request(this.endpoint(repo, "file"), { rev, path });
    const type = response.headers.get("X-Talos-Media-Type") ?? "";
    return {
      data: (await response.blob()).slice(0, undefined, type),
      kind: response.headers.get("X-Talos-Kind") ?? "binary",
      rev: response.headers.get("X-Talos-Revision") ?? rev,
    };
  }

  async formatReport(repo: string, rev: string, path: string, signal: AbortSignal): Promise<FormatReport> {
    const response = await this.request(this.endpoint(repo, "formats/inspect"), { rev, path }, { signal });
    return decodeFormatReport(await previewJson(response), rev, path);
  }

  async formatScene(repo: string, report: FormatReport, signal: AbortSignal): Promise<FormatScene> {
    const response = await this.request(this.endpoint(repo, "formats/scene"), {
      rev: report.snapshot, path: report.path,
    }, { signal });
    return decodeFormatScene(await previewJson(response), report);
  }

  async glb(repo: string, snapshot: string, path: string, signal: AbortSignal): Promise<ArrayBuffer> {
    if (!SNAPSHOT_ID.test(snapshot)) throw new Error("The GLB must belong to a fixed snapshot.");
    const response = await this.request(this.endpoint(repo, "file"), { rev: snapshot, path }, { signal });
    if (response.headers.get("X-Talos-Revision") !== snapshot) {
      await response.body?.cancel();
      throw new Error("The GLB response changed snapshots.");
    }
    return boundedBody(response, GLB_LIMIT);
  }

  async meshPreview(
    repo: string,
    rev: string,
    path: string,
    _side?: "base" | "head",
    extra?: Record<string, string>,
  ) {
    try {
      return await this.json<PreviewMeshData>(this.endpoint(repo, "mesh/preview"), {
        rev,
        path,
        ...(extra ?? {}),
      });
    } catch (error) {
      if (error instanceof HttpError && error.status === 404) return null;
      throw error;
    }
  }

  async meshPreviewDetail(
    repo: string,
    rev: string,
    path: string,
    { maxTriangles, original, extra, signal }: PreviewRequest & { extra?: Record<string, string>; signal?: AbortSignal },
  ): Promise<PreviewLoad | null> {
    try {
      const response = await this.request(this.endpoint(repo, "mesh/preview"), {
        ...(extra ?? {}), rev, path, format: "binary", max_triangles: String(maxTriangles),
        ...(original ? { original: "true" } : {}),
      }, { signal });
      const type = response.headers.get("Content-Type")?.split(";")[0].trim().toLowerCase();
      const snapshot = response.headers.get("X-Talos-Snapshot") ?? undefined;
      if (snapshot !== undefined && (!SNAPSHOT_ID.test(snapshot) || (SNAPSHOT_ID.test(rev) && rev !== snapshot))) {
        await response.body?.cancel();
        throw new Error("The preview response does not match the requested snapshot.");
      }
      if (type === "application/json") return { mesh: await response.json(), limit: LEGACY_LIMIT, snapshot };
      if (type !== "application/octet-stream") throw new Error("The server returned an unsupported mesh preview.");
      return { mesh: decodeBinaryPreview(await response.arrayBuffer()), limit: MAX_PREVIEW_TRIANGLES, snapshot };
    } catch (error) {
      if (error instanceof HttpError && error.status === 404) return null;
      if (error instanceof HttpError && error.status === 413) throw new PreviewLimitError(error.message);
      throw error;
    }
  }

  async startRun(repo: string, profile: string, options: RunOptions = {}): Promise<RunRecord> {
    return this.write<RunRecord>(this.endpoint(repo, "runs"), {
      profile, rev: options.rev, commit_message: options.commitMessage,
    });
  }

  listRuns = (repo: string, query?: Record<string, string>) =>
    this.json<{ runs: RunRecord[] }>(this.endpoint(repo, "runs"), query);

  getRun = (repo: string, runId: string) =>
    this.json<RunRecord>(this.endpoint(repo, `runs/${encodeURIComponent(runId)}`));

  cancelRun = (repo: string, runId: string) =>
    this.write<RunRecord>(this.endpoint(repo, `runs/${encodeURIComponent(runId)}/cancel`), {});

  getRunLog = async (repo: string, runId: string) =>
    (await this.request(this.endpoint(repo, `runs/${encodeURIComponent(runId)}/log`))).text();

  async streamRun(
    repo: string,
    runId: string,
    onEvent: (event: RunEvent) => void,
    signal: AbortSignal,
    options: { after?: number } = {},
  ): Promise<void> {
    if (signal.aborted) return;
    const query = options.after !== undefined && options.after >= 0 ? { after: String(options.after) } : undefined;
    const url = this.url(`ws/repos/${encodeURIComponent(repo)}/runs/${encodeURIComponent(runId)}`, query);
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    const accept = createEventDeduper(options.after ?? -1);
    await new Promise<void>((resolve, reject) => {
      const socket = new WebSocket(url);
      let settled = false;
      const abort = () => socket.close();
      socket.onmessage = ({ data }) => {
        const event = JSON.parse(data) as RunEvent;
        if (!accept(event)) return;
        onEvent(event);
        if (event.type === "done") {
          settled = true;
          resolve();
          socket.close();
        }
        if (event.type === "error") {
          settled = true;
          reject(new Error(event.message));
          socket.close();
        }
      };
      socket.onclose = () => {
        signal.removeEventListener("abort", abort);
        if (settled) return;
        if (signal.aborted) resolve();
        else reject(new Error("The run event stream disconnected."));
      };
      signal.addEventListener("abort", abort, { once: true });
    });
  }

  async run(repo: string, profile: string, onEvent: (event: RunEvent) => void, signal: AbortSignal, options: RunOptions = {}) {
    const { id } = await this.startRun(repo, profile, options);
    await this.streamRun(repo, id, onEvent, signal);
  }
}

export class StaticBundleClient implements ApiClient {
  readonly demoRefs: { base: string; head: string };
  readonly pluginBase = "plugins/";
  readonly reportFormats: readonly ReportFormat[];

  constructor(private readonly bundle: StaticDemoBundle, private readonly root = appRoot()) {
    this.demoRefs = { base: bundle.default_base, head: bundle.default_head };
    this.reportFormats = bundle.report_fsae_design ? ["markdown", "fsae_design"] : ["markdown"];
  }

  plugins = async (): Promise<PluginRegistry> =>
    (await checked(await fetch(new URL("plugins/index.json", this.root)))).json();

  async projects(): Promise<ProjectList> {
    return {
      projects: [{ id: "demo", name: this.bundle.status.pipeline?.project.name ?? "Demo" }],
      default: "demo",
      mode: "demo",
    };
  }

  async openProject(): Promise<Project> { throw new Error("The demo is read-only."); }
  async status() { return this.bundle.status; }
  async snapshots() { return this.bundle.snapshots; }
  async diff() { return this.bundle.diff; }
  async dag() { return this.bundle.dag; }
  async tree(): Promise<Tree> { return { rev: this.demoRefs.head, entries: [] }; }
  async file(): Promise<FileData> { throw new Error("Snapshot files are unavailable in this demo."); }
  async run(): Promise<void> { throw new Error("The demo is read-only."); }

  async meshPreview(_repo: string, rev: string, path: string, side?: "base" | "head") {
    const mesh = this.bundle.meshes[path];
    if (side === "base" || rev === this.demoRefs.base) return mesh?.base ?? null;
    return mesh?.head ?? mesh?.base ?? null;
  }

  async audit(_repo: string, actor?: string) {
    const { audit } = this.bundle;
    return actor ? { ...audit, entries: audit.entries.filter((entry) => entry.actor_type === actor) } : audit;
  }

  async report(_repo: string, _base: string, _head: string, format: ReportFormat) {
    return format === "fsae_design"
      ? this.bundle.report_fsae_design || this.bundle.report_markdown
      : this.bundle.report_markdown;
  }
}

export async function connectClient(): Promise<ApiClient> {
  const client = new HttpApiClient();
  try {
    const health = await client.json<{ ok: boolean }>("api/health", undefined, { signal: AbortSignal.timeout(1500) });
    if (health.ok === true) return client;
  } catch {
  }
  throw new Error("Could not connect to TalosCI.");
}
