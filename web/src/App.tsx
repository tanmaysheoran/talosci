import React, { useEffect, useState } from "react";
import { connectClient, HttpApiClient, HttpError, type ApiClient, type Session } from "./core/api";
import { ApiContext } from "./core/ApiContext";
import { Workbench } from "./shell/Workbench";
import { Login } from "./shell/Login";

export const App: React.FC = () => {
  const [client, setClient] = useState<ApiClient | null>(null);
  const [session, setSession] = useState<Session | null>(null);
  const [error, setError] = useState<string>();
  useEffect(() => {
    let active = true;
    connectClient().then(async (value) => {
      if (value instanceof HttpApiClient) {
        try {
          const session = await value.session();
          if (active) setSession(session);
        } catch (error) {
          if (!(error instanceof HttpError && error.status === 401)) throw error;
        }
      }
      if (active) setClient(value);
    }).catch((error: unknown) => { if (active) setError(error instanceof Error ? error.message : String(error)); });
    return () => { active = false; };
  }, []);
  if (!client) return <p className="page-container" role={error ? "alert" : "status"}>{error ?? "Connecting to TalosCI…"}</p>;
  if (client instanceof HttpApiClient && !session) return <Login client={client} onLogin={setSession} />;
  return <ApiContext.Provider value={client}>
    <Workbench session={session ?? undefined} onLogout={client instanceof HttpApiClient && session?.mode === "server" ? async () => {
      await client.logout();
      setSession(null);
    } : undefined} />
  </ApiContext.Provider>;
};
