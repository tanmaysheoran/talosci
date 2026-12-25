import { lazy } from "react";
import { usesFormatPreview } from "../core/formatPreview";
import { Registry } from "../core/registry";
import {
  BinaryViewer,
  ImageViewer,
  MarkdownViewer,
  ModelViewer,
  ParquetViewer,
  StlViewer,
  TextViewer,
  YamlDiffViewer,
} from "../viewers/files/Viewers";

export const registry = new Registry();
registry.registerDescriptorViewer({
  id: "engineering", title: "Engineering preview", match: usesFormatPreview,
  component: lazy(() => import("../viewers/engineering/EngineeringViewer")),
});
registry.registerViewer({ id: "markdown", title: "Markdown", match: ({ file }) => file.kind === "markdown", component: MarkdownViewer });
registry.registerViewer({ id: "code", title: "Source", match: ({ file }) => ["text", "yaml", "markdown"].includes(file.kind), component: TextViewer });
registry.registerViewer({ id: "yaml", title: "Semantic diff", match: ({ file }) => file.kind === "yaml", component: YamlDiffViewer });
registry.registerViewer({ id: "stl", title: "3D mesh", match: ({ file }) => file.kind === "stl", component: StlViewer });
registry.registerViewer({ id: "model", title: "3D mesh", match: ({ file }) => ["ply", "obj", "ugrid"].includes(file.kind), component: ModelViewer });
registry.registerViewer({ id: "parquet", title: "Table & chart", match: ({ file }) => file.kind === "parquet", component: ParquetViewer });
registry.registerViewer({ id: "image", title: "Image", match: ({ file }) => file.kind === "image", component: ImageViewer });
registry.registerViewer({ id: "binary", title: "Download", match: () => true, component: BinaryViewer });
