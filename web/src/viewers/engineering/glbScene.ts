import * as THREE from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { record, type ScenePart } from "../../core/formatPreview";
import { validateGlb } from "./glbValidation";

export interface GlbPart {
  object: THREE.Mesh;
  source: THREE.Material | THREE.Material[];
  description: ScenePart;
}

function disposeTextures(textures: Set<THREE.Texture>) {
  const images = new Set<unknown>();
  for (const texture of textures) {
    texture.dispose();
    const image: unknown = texture.image;
    if (image && !images.has(image) && typeof ImageBitmap !== "undefined" && image instanceof ImageBitmap) {
      image.close();
      images.add(image);
    }
  }
}

export async function parseGlb(bytes: ArrayBuffer) {
  validateGlb(bytes);
  const urls = new Set<string>();
  let finished = false;
  const manager = new THREE.LoadingManager();
  manager.setURLModifier((url) => {
    const prefix = `blob:${window.location.origin}/`;
    if (!url.startsWith(prefix) || !/^[0-9a-f-]{36}$/i.test(url.slice(prefix.length))) {
      throw new Error("The GLB requested an external resource.");
    }
    if (finished) {
      URL.revokeObjectURL(url);
      throw new Error("GLB loading has already finished.");
    }
    urls.add(url);
    return url;
  });
  const textures = new Set<THREE.Texture>();
  const geometries = new Set<THREE.BufferGeometry>();
  const materials = new Set<THREE.Material>();
  const dispose = () => {
    geometries.forEach((geometry) => geometry.dispose());
    materials.forEach((material) => material.dispose());
    disposeTextures(textures);
  };
  try {
    const gltf = await new GLTFLoader(manager).parseAsync(bytes, "");
    const parts: GlbPart[] = [];
    const seen = new Set<THREE.Object3D>();
    for (const scene of gltf.scenes) {
      scene.traverse((object) => {
        if (!(object instanceof THREE.Mesh) || seen.has(object)) return;
        seen.add(object);
        const source = object.material;
        const assigned = Array.isArray(source) ? source : [source];
        assigned.forEach((material) => {
          materials.add(material);
          if (material instanceof THREE.MeshBasicMaterial) material.toneMapped = false;
          for (const value of Object.values(material)) if (value instanceof THREE.Texture) textures.add(value);
        });
        geometries.add(object.geometry);
        object.geometry.computeBoundingBox();
        object.geometry.computeBoundingSphere();
      });
    }
    const definitions = await gltf.parser.getDependencies("texture") as (THREE.Texture | null)[];
    definitions.forEach((texture) => { if (texture) textures.add(texture); });
    if (definitions.some((texture) => !texture)) throw new Error("An embedded GLB texture could not be decoded.");

    gltf.scene.traverse((object) => {
      if (!(object instanceof THREE.Mesh)) return;
      const source = object.material;
      const assigned = Array.isArray(source) ? source : [source];
      const name = assigned.map((material) => material.name).filter(Boolean).join(", ");
      const properties: NonNullable<ScenePart["properties"]> = {};
      const base = assigned[0];
      if (base instanceof THREE.MeshStandardMaterial) {
        properties["Base color"] = `#${base.color.getHexString()}`;
        properties.Metallic = base.metalness;
        properties.Roughness = base.roughness;
        if (base.map) {
          properties["Base color texture"] = `${base.map.image.width} × ${base.map.image.height}`;
        }
      }
      const association = gltf.parser.associations.get(object) as { nodes?: number; meshes?: number; primitives?: number } | undefined;
      let current: THREE.Object3D | null = object;
      let nodeIndex: number | undefined;
      while (current && nodeIndex === undefined) {
        nodeIndex = gltf.parser.associations.get(current)?.nodes;
        current = current.parent;
      }
      if (nodeIndex !== undefined) properties["Node index"] = nodeIndex;
      if (association?.meshes !== undefined) properties["Mesh index"] = association.meshes;
      if (association?.primitives !== undefined) properties["Primitive index"] = association.primitives;
      const node: unknown = nodeIndex === undefined ? null : gltf.parser.json.nodes[nodeIndex];
      const nodeName = record(node) && typeof node.name === "string" && node.name ? node.name : object.name;
      const sourceId = nodeIndex !== undefined && association?.primitives !== undefined
        ? `node-${nodeIndex}/primitive-${association.primitives}` : `primitive-${parts.length}`;
      parts.push({
        object, source, description: {
          id: sourceId,
          name: nodeName || `Primitive ${parts.length + 1}`,
          first_triangle: 0,
          triangle_count: (object.geometry.index?.count ?? object.geometry.getAttribute("position").count) / 3,
          ...(name ? { material: name } : {}),
          properties,
        },
      });
    });
    if (!parts.length) throw new Error("The active GLB scene contains no triangle surfaces.");
    return { root: gltf.scene, parts, dispose };
  } catch (error) {
    dispose();
    throw error;
  } finally {
    finished = true;
    urls.forEach((url) => URL.revokeObjectURL(url));
  }
}
