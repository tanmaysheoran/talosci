import type {
  AuditPayload, DagPayload, EnrichedDiffPayload, PreviewMeshData, RepoStatusPayload,
  SnapshotsPayload, StaticDemoBundle,
} from "../types";

export interface Project {
  id: string;
  name: string;
  path?: string;
  role?: "read" | "write" | "admin";
}

export interface Session {
  user: { username: string; admin: boolean };
  mode: "local" | "server" | "standalone";
}

export interface ProjectList {
  projects: Project[];
  default: string | null;
  mode: Session["mode"] | "demo";
}

export type ProjectTemplate = "fsae-rear-wing" | "f1-rear-wing";

export interface RunEvent {
  timestamp: string;
  level: string;
  type?: string;
  message: string;
  meta?: Record<string, unknown>;
}

export interface Tree {
  rev: string | null;
  entries: { path: string; artifact_id: string }[];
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

export interface ApiClient {
  readonly demoRefs?: { base: string; head: string };
  projects(): Promise<ProjectList>;
  createProject?(name: string, template?: ProjectTemplate): Promise<Project>;
  openProject(path: string): Promise<Project>;
  status(repo: string): Promise<RepoStatusPayload>;
  snapshots(repo: string): Promise<SnapshotsPayload>;
  diff(repo: string, base: string, head: string): Promise<EnrichedDiffPayload>;
  meshPreview(repo: string, rev: string, path: string, side?: "base" | "head"): Promise<PreviewMeshData | null>;
  dag(repo: string, rev: string): Promise<DagPayload>;
  audit(repo: string, actor?: string): Promise<AuditPayload>;
  report(repo: string, base: string, head: string, format: ReportFormat): Promise<string>;
  tree(repo: string, rev: string): Promise<Tree>;
  file(repo: string, rev: string, path: string): Promise<FileData>;
  run(repo: string, profile: string, onEvent: (event: RunEvent) => void, signal: AbortSignal, options?: RunOptions): Promise<void>;
  mutate?<T>(repo: string, path: string, body?: unknown, method?: string): Promise<T>;
  repoData?<T>(repo: string, path: string): Promise<T>;
  account?<T>(path: string, body?: unknown, method?: string): Promise<T>;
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

export class HttpApiClient implements ApiClient {
  constructor(private readonly base = new URL(import.meta.env.BASE_URL, window.location.href)) {}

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
      headers: { "Content-Type": "application/json", "X-Talos-Request": "1" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  }

  projects = () => this.json<ProjectList>("api/projects");
  session = () => this.json<Session>("api/session");
  login = (username: string, password: string) => this.write<Session>("api/session", { username, password });
  logout = () => this.write("api/session", undefined, "DELETE");
  account = <T,>(path: string, body?: unknown, method?: string) => method
    ? this.write<T>(`api/admin/${path}`, body, method)
    : this.json<T>(`api/admin/${path}`);
  openProject = (path: string) => this.write<Project>("api/projects", { path });
  createProject = (name: string, template?: ProjectTemplate) => this.write<Project>("api/projects", { name, template });
  mutate = <T,>(repo: string, path: string, body?: unknown, method?: string) =>
    this.write<T>(this.endpoint(repo, path), body, method);
  repoData = <T,>(repo: string, path: string) => this.json<T>(this.endpoint(repo, path));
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
  tree = (repo: string, rev: string) => this.json<Tree>(this.endpoint(repo, "tree"), { rev }, { cache: "no-cache" });

  async file(repo: string, rev: string, path: string): Promise<FileData> {
    const response = await this.request(this.endpoint(repo, "file"), { rev, path });
    const type = response.headers.get("X-Talos-Media-Type") ?? "";
    return {
      data: (await response.blob()).slice(0, undefined, type),
      kind: response.headers.get("X-Talos-Kind") ?? "binary",
      rev: response.headers.get("X-Talos-Revision") ?? rev,
    };
  }

  async meshPreview(repo: string, rev: string, path: string) {
    try {
      return await this.json<PreviewMeshData>(this.endpoint(repo, "mesh/preview"), { rev, path });
    } catch {
      return null;
    }
  }

  async run(repo: string, profile: string, onEvent: (event: RunEvent) => void, signal: AbortSignal, options: RunOptions = {}) {
    const { id } = await this.write<{ id: string }>(this.endpoint(repo, "runs"), {
      profile, rev: options.rev, commit_message: options.commitMessage,
    });
    if (signal.aborted) return;
    const url = this.url(`ws/repos/${encodeURIComponent(repo)}/runs/${encodeURIComponent(id)}`);
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    await new Promise<void>((resolve, reject) => {
      const socket = new WebSocket(url);
      const abort = () => socket.close();
      socket.onmessage = ({ data }) => {
        const event = JSON.parse(data) as RunEvent;
        onEvent(event);
        if (event.type === "done") { resolve(); socket.close(); }
        if (event.type === "error") { reject(new Error(event.message)); socket.close(); }
      };
      socket.onclose = () => {
        signal.removeEventListener("abort", abort);
        if (signal.aborted) resolve();
        else reject(new Error("The run event stream disconnected."));
      };
      signal.addEventListener("abort", abort, { once: true });
    });
  }
}

export class StaticBundleClient implements ApiClient {
  readonly demoRefs: { base: string; head: string };

  constructor(private readonly bundle: StaticDemoBundle) {
    this.demoRefs = { base: bundle.default_base, head: bundle.default_head };
  }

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
    // The published demo has no API.
  }
  const bundle = await client.json<StaticDemoBundle>("demo-data.json").catch(() => null);
  if (bundle?.mode !== "static_demo") throw new Error("Could not connect to TalosCI.");
  return new StaticBundleClient(bundle);
}
