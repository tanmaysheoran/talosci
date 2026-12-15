import React, { createContext, useCallback, useContext, useState } from "react";
import type { ApiClient, Project, ProjectList, Session } from "../core/api";
import { useResource } from "../core/useResource";

export interface SessionContextValue {
  client: ApiClient;
  session?: Session;
  mode: ProjectList["mode"];
  staticDemo: boolean;
  projects: Project[];
  defaultProject: string | null;
  projectsLoading: boolean;
  projectsError?: string;
  refreshProjects: () => void;
  onLogout?: () => Promise<void>;
}

const SessionContext = createContext<SessionContextValue | null>(null);

export const SessionProvider: React.FC<{
  client: ApiClient;
  session?: Session;
  onLogout?: () => Promise<void>;
  children: React.ReactNode;
}> = ({ client, session, onLogout, children }) => {
  const [version, setVersion] = useState(0);
  const load = useCallback(() => client.projects(true), [client, version]);
  const res = useResource(load, "projects-summary");
  const refreshProjects = useCallback(() => setVersion((v) => v + 1), []);
  const staticDemo = Boolean(client.demoRefs);
  const mode: ProjectList["mode"] = res.data?.mode ?? (staticDemo ? "demo" : session?.mode ?? "standalone");

  return (
    <SessionContext.Provider
      value={{
        client,
        session,
        mode,
        staticDemo,
        projects: res.data?.projects ?? [],
        defaultProject: res.data?.default ?? null,
        projectsLoading: res.loading,
        projectsError: res.error,
        refreshProjects,
        onLogout,
      }}
    >
      {children}
    </SessionContext.Provider>
  );
};

export function useSession(): SessionContextValue {
  const context = useContext(SessionContext);
  if (!context) throw new Error("SessionProvider is missing.");
  return context;
}
