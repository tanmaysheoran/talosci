import type { RouteObject } from "react-router";
import { AccountSettingsPage } from "../pages/AccountSettingsPage";
import { ActionsPage } from "../pages/ActionsPage";
import { BlobPage } from "../pages/code/BlobPage";
import { CodePage } from "../pages/code/CodePage";
import { CommitsPage } from "../pages/CommitsPage";
import { ComparePage } from "../pages/ComparePage";
import { DashboardPage } from "../pages/DashboardPage";
import { NewProjectPage } from "../pages/NewProjectPage";
import { PullDetailPage } from "../pages/PullDetailPage";
import { PullsPage } from "../pages/PullsPage";
import { RepoAuditPage } from "../pages/RepoAuditPage";
import { RepoBranchesPage } from "../pages/RepoBranchesPage";
import { RepoSettingsPage } from "../pages/RepoSettingsPage";
import { RunPage } from "../pages/RunPage";
import { AppLayout } from "../shell/AppLayout";
import { RepoLayout } from "../shell/RepoLayout";

export const routes: RouteObject[] = [
  {
    path: "/",
    Component: AppLayout,
    children: [
      { index: true, Component: DashboardPage },
      { path: "new", Component: NewProjectPage },
      { path: "settings", Component: AccountSettingsPage },
      {
        path: ":repo",
        Component: RepoLayout,
        children: [
          { index: true, Component: CodePage },
          { path: "tree/*", Component: CodePage },
          { path: "blob/*", Component: BlobPage },
          { path: "commits", Component: CommitsPage },
          { path: "commits/*", Component: CommitsPage },
          { path: "compare", Component: ComparePage },
          { path: "compare/*", Component: ComparePage },
          { path: "pulls", Component: PullsPage },
          { path: "pulls/:prNumber", Component: PullDetailPage },
          { path: "actions", Component: ActionsPage },
          { path: "actions/:runId", Component: RunPage },
          { path: "branches", Component: RepoBranchesPage },
          { path: "audit", Component: RepoAuditPage },
          { path: "settings", Component: RepoSettingsPage },
        ],
      },
    ],
  },
];
