import { useCallback, useState, type FormEvent } from "react";
import type { ApiClient, Project, Session } from "../../core/api";
import { useResource } from "../../core/useResource";

interface Token { id: string; label: string; username: string }
interface Member { username: string; role: string }
interface User { username: string; admin: boolean }
interface Usage { users: Record<string, number>; repos: Record<string, number>; quotas: { scope: string; name: string; atr_units: number }[] }

export interface AccountProps {
  client: ApiClient;
  repo?: string;
  session?: Session;
  role?: Project["role"];
}

export function Account({ client, repo = "", session, role }: AccountProps) {
  const [version, setVersion] = useState(0);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [secret, setSecret] = useState("");
  const [displayName, setDisplayName] = useState(session?.user.display_name ?? "");
  const [email, setEmail] = useState(session?.user.email ?? "");
  const [savingProfile, setSavingProfile] = useState(false);
  const api = client.account;
  const admin = session?.user.admin;
  const repoAdmin = repo && (admin || role === "admin");
  const load = useCallback(async () => {
    if (!api) throw new Error("Accounts are unavailable.");
    const [tokens, users, members, usage] = await Promise.all([
      api<{ tokens: Token[] }>("tokens"),
      admin ? api<{ users: User[] }>("users") : null,
      repoAdmin ? api<{ members: Member[] }>(`repos/${encodeURIComponent(repo)}/members`) : null,
      admin ? api<Usage>("usage") : null,
    ]);
    return { tokens: tokens.tokens, users: users?.users, members: members?.members, usage };
  }, [api, admin, repoAdmin, repo, version]);
  const result = useResource(load);

  async function saveProfile(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!client.updateProfile || savingProfile) return;
    setError("");
    setNotice("");
    setSavingProfile(true);
    try {
      const updated = await client.updateProfile({
        display_name: displayName.trim() || null,
        email: email.trim() || null,
      });
      setDisplayName(updated.user.display_name ?? "");
      setEmail(updated.user.email ?? "");
      setNotice("Profile saved.");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSavingProfile(false);
    }
  }

  async function change(path: string, method: string, body?: unknown) {
    setError("");
    setNotice("");
    setSecret("");
    try {
      const response = await api!<{ token?: string }>(path, body, method);
      setSecret(response.token ?? "");
      setVersion((value) => value + 1);
    } catch (error) {
      setError(error instanceof Error ? error.message : String(error));
    }
  }

  function fields(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    return new FormData(event.currentTarget);
  }

  const membersPath = `repos/${encodeURIComponent(repo)}/members`;
  return (
    <div className="page-container account-grid">
      {(error || result.error) && <p role="alert">{error || result.error}</p>}
      {notice && <p className="form-notice" role="status">{notice}</p>}
      {secret && <p role="status">Copy this token now: <code>{secret}</code></p>}
      {client.updateProfile && (
        <section className="section-panel account-form">
          <h2>Profile</h2>
          <form className="account-form" onSubmit={(event) => void saveProfile(event)}>
            <label>
              Display name
              <input
                name="display_name"
                value={displayName}
                placeholder={session?.user.username ?? "Ada Lovelace"}
                onChange={(event) => setDisplayName(event.target.value)}
                disabled={savingProfile}
                maxLength={128}
              />
            </label>
            <label>
              Email
              <input
                name="email"
                type="email"
                value={email}
                placeholder="ada@example.com"
                onChange={(event) => setEmail(event.target.value)}
                disabled={savingProfile}
                maxLength={254}
              />
            </label>
            <button className="btn" type="submit" disabled={savingProfile}>
              {savingProfile ? "Saving…" : "Save profile"}
            </button>
          </form>
        </section>
      )}
      <section className="section-panel account-form">
        <h2>Personal access tokens</h2>
        {result.data?.tokens.map((token) => <div className="account-row" key={token.id}>
          <span>{token.label} · {token.username}</span>
          <button type="button" className="btn" onClick={() => void change(`tokens/${token.id}`, "DELETE")}>Revoke</button>
        </div>)}
        <form className="account-row" onSubmit={(event) => { const form = fields(event); void change("tokens", "POST", { label: form.get("label") }); }}>
          <label>Token label<input name="label" required /></label>
          <button className="btn" type="submit">Create token</button>
        </form>
      </section>
      {admin && <section className="section-panel account-form">
        <h2>Users</h2>
        {result.data?.users?.map((user) => <span key={user.username}>{user.username}{user.admin ? " · admin" : ""}</span>)}
        <form className="account-form" onSubmit={(event) => {
          const form = fields(event);
          event.currentTarget.reset();
          void change("users", "POST", { username: form.get("username"), password: form.get("password"), admin: form.has("admin") });
        }}>
          <label>Username<input name="username" required /></label>
          <label>Initial password<input name="password" type="password" autoComplete="new-password" minLength={8} required /></label>
          <label><input type="checkbox" name="admin" /> Server admin</label>
          <button className="btn" type="submit">Add user</button>
        </form>
      </section>}
      {repoAdmin && <section className="section-panel account-form">
        <h2>Project membership · {repo}</h2>
        {result.data?.members?.map((member) => <div className="account-row" key={member.username}>
          <span>{member.username} · {member.role}</span>
          <button type="button" className="btn" onClick={() => void change(`${membersPath}?username=${encodeURIComponent(member.username)}`, "DELETE")}>Remove</button>
        </div>)}
        <form className="account-row" onSubmit={(event) => {
          const form = fields(event); void change(membersPath, "PUT", { username: form.get("username"), role: form.get("role") });
        }}>
          <label>Member username<input name="username" required /></label>
          <label>Role<select name="role" className="ref-select"><option>read</option><option>write</option><option>admin</option></select></label>
          <button className="btn" type="submit">Set role</button>
        </form>
      </section>}
      {admin && <section className="section-panel account-form">
        <h2>ATR usage and quotas</h2>
        {(["users", "repos"] as const).map((scope) => <div key={scope}><h3>{scope === "users" ? "By user" : "By project"}</h3>
          {Object.entries(result.data?.usage?.[scope] ?? {}).map(([name, units]) => <div key={name}>{name} · {units.toFixed(4)} AU</div>)}
        </div>)}
        {result.data?.usage?.quotas.map((quota) => <div key={`${quota.scope}:${quota.name}`}>{quota.scope} · {quota.name} · {quota.atr_units} AU cap</div>)}
        <form className="account-row" onSubmit={(event) => {
          const form = fields(event); const units = form.get("units");
          void change("usage", "PUT", { scope: form.get("scope"), name: form.get("name"), atr_units: units === "" ? null : Number(units) });
        }}>
          <label>Scope<select name="scope" className="ref-select"><option>user</option><option>repo</option></select></label>
          <label>Name<input name="name" required /></label>
          <label>ATR cap (blank removes)<input name="units" type="number" min={0} step="any" /></label>
          <button className="btn" type="submit">Set quota</button>
        </form>
      </section>}
    </div>
  );
}
