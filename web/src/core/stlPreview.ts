import { STLLoader } from "three/examples/jsm/loaders/STLLoader.js";
import type { PreviewMeshData } from "../types";

/** Parse a complete STL in the browser when the server cannot provide a preview. */
export async function parseStlPreview(data: Blob): Promise<PreviewMeshData> {
  const geometry = new STLLoader().parse(await data.arrayBuffer());
  try {
    const position = geometry.getAttribute("position");
    const triangles = Math.floor(position.count / 3);
    geometry.computeBoundingBox();
    return {
      positions: position.array as Float32Array,
      normals: geometry.getAttribute("normal").array as Float32Array,
      indices: Uint32Array.from({ length: triangles * 3 }, (_, index) => index),
      vertex_count: position.count,
      preview_triangle_count: triangles,
      original_triangle_count: triangles,
      decimated: false,
      bbox_min: geometry.boundingBox!.min.toArray(),
      bbox_max: geometry.boundingBox!.max.toArray(),
    };
  } finally {
    geometry.dispose();
  }
}
