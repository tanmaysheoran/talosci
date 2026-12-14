import { Registry } from "../core/registry";
import { copyText } from "../core/clipboard";
import { AuditTab, BranchesTab, DagTab, DiffTab } from "../viewers/review";
import { ReplayViewer } from "../viewers/replay/ReplayViewer";
import { Account } from "../viewers/account/Account";
import { BranchesPanel, ChangesPanel, FilesPanel } from "../viewers/files/SidebarPanels";
import { BinaryViewer, ImageViewer, MarkdownViewer, ParquetViewer, StlViewer, TextViewer, YamlDiffViewer } from "../viewers/files/Viewers";

export const registry = new Registry();
registry.registerTabType({ id: "diff", title: "Diff & Review", icon: "diff", component: DiffTab });
registry.registerTabType({ id: "replay", title: "Replay", icon: "replay", component: ReplayViewer });
registry.registerTabType({ id: "dag", title: "Simulation DAG", icon: "dag", component: DagTab });
registry.registerTabType({ id: "branches", title: "Branches", icon: "branch", component: BranchesTab });
registry.registerTabType({ id: "audit", title: "Compute & Audit", icon: "activity", component: AuditTab });
registry.registerTabType({ id: "account", title: "Account", icon: "user", component: Account });
registry.registerSidebarPanel({ id: "files", title: "Files", icon: "folder", component: FilesPanel });
registry.registerSidebarPanel({ id: "branches", title: "Branches", icon: "branch", component: BranchesPanel });
registry.registerSidebarPanel({ id: "changes", title: "Changes", icon: "diff", component: ChangesPanel });
registry.registerViewer({ id: "markdown", title: "Markdown", match: ({ file }) => file.kind === "markdown", component: MarkdownViewer });
registry.registerViewer({ id: "code", title: "Source", match: ({ file }) => ["text", "yaml", "markdown"].includes(file.kind), component: TextViewer });
registry.registerViewer({ id: "yaml", title: "Semantic diff", match: ({ file }) => file.kind === "yaml", component: YamlDiffViewer });
registry.registerViewer({ id: "stl", title: "3D mesh", match: ({ file }) => file.kind === "stl", component: StlViewer });
registry.registerViewer({ id: "parquet", title: "Table & chart", match: ({ file }) => file.kind === "parquet", component: ParquetViewer });
registry.registerViewer({ id: "image", title: "Image", match: ({ file }) => file.kind === "image", component: ImageViewer });
registry.registerViewer({ id: "binary", title: "Download", match: () => true, component: BinaryViewer });
registry.registerCommand({
  id: "copy-link", title: "Copy workspace link",
  run: () => copyText(window.location.href),
});
