import React, { useState } from "react";
import { RouterProvider, type DataRouter } from "react-router";
import { PluginsProvider } from "./app/PluginsContext";
import { SessionProvider } from "./app/SessionContext";
import { ThemeProvider } from "./app/ThemeContext";
import { ConfirmProvider } from "./components/ui/Dialog";
import { FormDialogProvider } from "./components/ui/FormDialog";
import { MenuProvider } from "./components/ui/Menu";
import { NoticeProvider } from "./components/ui/Notice";
import { HttpApiClient, type ApiClient, type Session } from "./core/api";
import { ApiContext } from "./core/ApiContext";
import { Login } from "./shell/Login";

export const App: React.FC<{
  client: ApiClient;
  initialSession: Session | null;
  router: DataRouter;
}> = ({ client, initialSession, router }) => {
  const [session, setSession] = useState<Session | null>(initialSession);

  return (
    <ThemeProvider>
      <NoticeProvider>
        <ConfirmProvider>
          <FormDialogProvider>
            <MenuProvider>
              <ApiContext.Provider value={client}>
                {client instanceof HttpApiClient && !session ? (
                  <Login client={client} onLogin={setSession} />
                ) : (
                  <SessionProvider
                    client={client}
                    session={session ?? undefined}
                    onLogout={
                      client instanceof HttpApiClient && session?.mode === "server"
                        ? async () => {
                            await client.logout();
                            setSession(null);
                          }
                        : undefined
                    }
                  >
                    <PluginsProvider client={client}>
                      <RouterProvider router={router} />
                    </PluginsProvider>
                  </SessionProvider>
                )}
              </ApiContext.Provider>
            </MenuProvider>
          </FormDialogProvider>
        </ConfirmProvider>
      </NoticeProvider>
    </ThemeProvider>
  );
};
