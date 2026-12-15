import { useEffect, useState, type FormEvent } from "react";
import type { AuthProviderInfo, HttpApiClient, Session } from "../core/api";

export function Login({ client, onLogin }: { client: HttpApiClient; onLogin: (session: Session) => void }) {
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [providers, setProviders] = useState<AuthProviderInfo[]>([]);

  useEffect(() => {
    let active = true;
    client.authProviders()
      .then((res) => {
        if (active && Array.isArray(res.providers)) setProviders(res.providers);
      })
      .catch(() => {
        // Ignore if provider discovery is unavailable
      });
    return () => {
      active = false;
    };
  }, [client]);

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

  return (
    <main className="login-page">
      <form className="section-panel account-form" onSubmit={submit}>
        <h1>TalosCI</h1>
        <label>Username<input autoComplete="username" name="username" required autoFocus /></label>
        <label>Password<input autoComplete="current-password" type="password" name="password" required /></label>
        <button className="btn btn-primary" type="submit" disabled={busy}>{busy ? "Signing in…" : "Sign in"}</button>
        {providers.length > 0 && (
          <>
            <div className="sso-divider"><span>or sign in with</span></div>
            <div className="sso-btn-list">
              {providers.map((provider) => (
                <a
                  key={provider.id}
                  className="btn sso-btn"
                  href={client.authLoginUrl(provider.login_url)}
                >
                  Continue with {provider.name}
                </a>
              ))}
            </div>
          </>
        )}
        {error && <p role="alert">{error}</p>}
      </form>
    </main>
  );
}
