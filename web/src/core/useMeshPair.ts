import { useMemo } from "react";
import type { PreviewMeshData } from "../types";
import type { ApiClient } from "./api";
import { previewSource } from "./previewSource";
import { useMeshPreview, type MeshPreviewResult } from "./useMeshPreview";

export interface MeshPairResult extends Omit<MeshPreviewResult, "meshes"> {
  baseMesh: PreviewMeshData | null;
  headMesh: PreviewMeshData | null;
}

export function useMeshPair(
  client: ApiClient,
  repo: string,
  baseId: string,
  headId: string,
  meshPath: string,
): MeshPairResult {
  const source = useMemo(
    () => meshPath
      ? previewSource(client, repo, JSON.stringify([repo, baseId, headId, meshPath]), [
          { rev: baseId, path: meshPath, side: "base" },
          { rev: headId, path: meshPath, side: "head" },
        ])
      : null,
    [client, repo, baseId, headId, meshPath],
  );
  const { meshes, ...result } = useMeshPreview(source);
  return { ...result, baseMesh: meshes[0] ?? null, headMesh: meshes[1] ?? null };
}
