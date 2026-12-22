import { defineConfig } from "@playwright/test";

const externalServer = Boolean(process.env.TALOS_E2E_URL || process.env.TALOS_STANDALONE_E2E_URL);
const staticUrl = `http://127.0.0.1:${process.env.TALOS_STATIC_E2E_PORT ?? "4173"}`;

export default defineConfig({
  testDir: "./e2e",
  workers: 1,
  retries: process.env.CI ? 1 : 0,
  use: { baseURL: staticUrl, trace: "retain-on-failure" },
  webServer: externalServer
    ? undefined
    : {
        command: `npm run preview -- --host 127.0.0.1 --port ${new URL(staticUrl).port}`,
        url: staticUrl,
        reuseExistingServer: !process.env.CI,
      },
});
