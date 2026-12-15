import { useCallback } from "react";
import type { ApiClient } from "./api";
import { useResource } from "./useResource";
import type { PreviewMeshData } from "../types";

export interface MeshPairResult {
  baseMesh: PreviewMeshData | null;
  headMesh: PreviewMeshData | null;
  loading: boolean;
  error: string | null;
}

export function useMeshPair(
  client: ApiClient,
  repo: string,
  baseId: string,
  headId: string,
  meshPath: string,
): MeshPairResult {
  const loadMeshes = useCallback(
    () =>
      Promise.all([
        client.meshPreview(repo, baseId, meshPath, "base"),
        client.meshPreview(repo, headId, meshPath, "head"),
      ]),
    [client, repo, baseId, headId, meshPath],
  );
  const { data, loading, error } = useResource(meshPath ? loadMeshes : null);
  const [baseMesh, headMesh] = data ?? [null, null];
  return { baseMesh, headMesh, loading, error: error ?? null };
}
