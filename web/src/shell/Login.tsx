import { useState, type FormEvent } from "react";
import type { HttpApiClient, Session } from "../core/api";

export function Login({ client, onLogin }: { client: HttpApiClient; onLogin: (session: Session) => void }) {
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const fields = new FormData(event.currentTarget);
    setBusy(true);
    setError("");
    try {
      onLogin(await client.login(String(fields.get("username")), String(fields.get("password"))));
    } catch (error) {
      setError(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }
  return <main className="login-page">
    <form className="section-panel account-form" onSubmit={submit}>
      <h1>TalosCI</h1>
      <label>Username<input autoComplete="username" name="username" required autoFocus /></label>
      <label>Password<input autoComplete="current-password" type="password" name="password" required /></label>
      <button className="btn btn-primary" type="submit" disabled={busy}>{busy ? "Signing in…" : "Sign in"}</button>
      {error && <p role="alert">{error}</p>}
    </form>
  </main>;
}
