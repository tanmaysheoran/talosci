import React from "react";
import ReactDOM from "react-dom/client";
import { createBrowserRouter, createHashRouter } from "react-router";
import { clearLegacyStorage, migrateLegacyUrl } from "./app/legacyUrl";
import { routes } from "./app/routes";
import { App } from "./App";
import { appRoot, connectClient, HttpApiClient, HttpError, type ApiClient, type Session } from "./core/api";
import "./styles.css";

const rootEl = document.getElementById("root")!;
const root = ReactDOM.createRoot(rootEl);

root.render(
  <p className="page-container" role="status">
    Connecting to TalosCI…
  </p>,
);

async function bootstrap() {
  clearLegacyStorage();
  const client: ApiClient = await connectClient();
  let initialSession: Session | null = null;

  if (client instanceof HttpApiClient) {
    try {
      initialSession = await client.session();
    } catch (error) {
      if (!(error instanceof HttpError && error.status === 401)) {
        throw error;
      }
    }
  }

  const isDemo = Boolean(client.demoRefs);
  migrateLegacyUrl(isDemo ? "hash" : "browser");

  const basePath = appRoot().pathname.replace(/\/$/, "");
  const router = isDemo
    ? createHashRouter(routes)
    : createBrowserRouter(routes, basePath ? { basename: basePath } : undefined);

  root.render(
    <React.StrictMode>
      <App client={client} initialSession={initialSession} router={router} />
    </React.StrictMode>,
  );
}

bootstrap().catch((error: unknown) => {
  const message = error instanceof Error ? error.message : String(error);
  root.render(
    <p className="page-container" role="alert">
      {message}
    </p>,
  );
});
