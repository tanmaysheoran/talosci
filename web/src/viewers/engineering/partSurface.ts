import * as THREE from "three";
import type { FormatScene, SceneField, ScenePart } from "../../core/formatPreview";
import type { parseGlb } from "./glbScene";
import { drawFaces, faceOwners, NO_PARTS, UNASSIGNED, visibleFaces, type PartSet } from "./partVisibility";
import { fieldColors, fieldRange, ownerBox, partBox, sourceGeometry } from "./sceneGeometry";

export interface SceneDisplay {
  field: SceneField | undefined;
  original: boolean;
  wireframe: boolean;
  hidden: PartSet;
  selected: PartSet;
}

export interface SurfaceHit {
  part: number;
  face: number | null;
}

export interface PartSurface {
  root: THREE.Object3D;
  parts: ScenePart[];
  /** Triangles that belong to no part. */
  unassigned: number;
  show(display: SceneDisplay): void;
  /** Bounds of a part, or an empty box when it has no surface. */
  boxOf(part: number): THREE.Box3;
  locate(hit: THREE.Intersection): SurfaceHit;
  dispose(): void;
}

interface SampledSurface {
  geometry: THREE.BufferGeometry;
  corners: Uint32Array;
  field?: SceneField;
}

function neutralMaterial(color: number): THREE.MeshStandardMaterial {
  return new THREE.MeshStandardMaterial({ color, roughness: 0.82, side: THREE.DoubleSide });
}

export function nativeSurface(scene: FormatScene, color: number): PartSurface {
  const source = scene.geometry!;
  const parts = scene.objects;
  const geometry = sourceGeometry(source);
  const complete = geometry.index!.array.slice();
  const owners = faceOwners(parts, complete.length / 3);
  const neutral = neutralMaterial(color);
  const original = neutral.clone();
  original.vertexColors = Boolean(source.vertex_colors);
  if (original.vertexColors) original.color.set(0xffffff);
  const overlay = new THREE.MeshBasicMaterial({ vertexColors: true, side: THREE.DoubleSide, toneMapped: false });
  const mesh: THREE.Mesh<THREE.BufferGeometry, THREE.Material> = new THREE.Mesh(geometry, original);
  const drawn = new Map<THREE.BufferGeometry, PartSet>([[geometry, NO_PARTS]]);
  const boxes = new Map<number, THREE.Box3>();
  let sampled: SampledSurface | undefined;
  let hidden = NO_PARTS;
  let faces: Uint32Array | null = null;

  const separateCorners = (): SampledSurface => {
    drawFaces(geometry, complete, null);
    drawn.set(geometry, NO_PARTS);
    const separated = geometry.toNonIndexed();
    const corners = Uint32Array.from(complete, (_, corner) => corner);
    separated.setIndex(new THREE.BufferAttribute(corners.slice(), 1));
    drawn.set(separated, NO_PARTS);
    return { geometry: separated, corners };
  };

  return {
    root: mesh,
    parts,
    unassigned: owners.reduce((count, owner) => owner === UNASSIGNED ? count + 1 : count, 0),
    show(next) {
      for (const material of [neutral, original, overlay]) material.wireframe = next.wireframe;
      if (next.hidden !== hidden) {
        hidden = next.hidden;
        faces = visibleFaces(owners, hidden);
      }
      if (!next.field) {
        mesh.geometry = geometry;
        mesh.material = next.original ? original : neutral;
      } else {
        sampled ??= separateCorners();
        if (next.field !== sampled.field) {
          sampled.geometry.dispose();
          sampled.geometry.setAttribute("color", fieldColors(source, next.field, fieldRange(next.field)));
          sampled.field = next.field;
        }
        mesh.geometry = sampled.geometry;
        mesh.material = overlay;
      }
      if (drawn.get(mesh.geometry) === hidden) return;
      drawFaces(mesh.geometry, next.field ? sampled!.corners : complete, faces);
      drawn.set(mesh.geometry, hidden);
    },
    boxOf(part) {
      const box = boxes.get(part) ?? (part === UNASSIGNED ? ownerBox(source, owners, part) : partBox(scene, part));
      boxes.set(part, box);
      return box;
    },
    locate({ faceIndex }) {
      if (faceIndex == null) return { part: UNASSIGNED, face: null };
      const face = faces ? faces[faceIndex] : faceIndex;
      return { part: owners[face], face };
    },
    dispose() {
      geometry.dispose();
      sampled?.geometry.dispose();
      for (const material of [neutral, original, overlay]) material.dispose();
    },
  };
}

type Model = Awaited<ReturnType<typeof parseGlb>>;
type WireframeMaterial = THREE.Material & { wireframe: boolean };

function hasWireframe(material: THREE.Material): material is WireframeMaterial {
  return "wireframe" in material && typeof material.wireframe === "boolean";
}

function ownBox({ geometry, matrixWorld }: THREE.Mesh): THREE.Box3 {
  const box = new THREE.Box3();
  const positions = geometry.getAttribute("position");
  const point = new THREE.Vector3();
  for (let vertex = 0; vertex < positions.count; vertex++) {
    box.expandByPoint(point.fromBufferAttribute(positions, vertex).applyMatrix4(matrixWorld));
  }
  return box;
}

export function glbSurface(model: Model, color: number): PartSurface {
  const neutral = neutralMaterial(color);
  const flatNeutral = neutral.clone();
  flatNeutral.flatShading = true;
  const partOf = new Map<THREE.Object3D, number>(model.parts.map(({ object }, part) => [object, part]));
  const authored = new Map(model.parts
    .flatMap(({ source }) => source)
    .filter(hasWireframe)
    .map((material) => [material, material.wireframe]));
  model.root.updateMatrixWorld(true);
  const boxes = model.parts.map(({ object }) => ownBox(object));

  return {
    root: model.root,
    parts: model.parts.map(({ description }) => description),
    unassigned: 0,
    show(next) {
      neutral.wireframe = flatNeutral.wireframe = next.wireframe;
      for (const [material, wireframe] of authored) material.wireframe = next.wireframe || wireframe;
      model.parts.forEach(({ object, source }, part) => {
        object.material = next.original ? source : object.geometry.hasAttribute("normal") ? neutral : flatNeutral;
        if (next.hidden.has(part)) object.layers.disableAll();
        else object.layers.set(0);
      });
    },
    boxOf: (part) => boxes[part] ?? new THREE.Box3(),
    locate: ({ object }) => ({ part: partOf.get(object) ?? UNASSIGNED, face: null }),
    dispose() {
      neutral.dispose();
      flatNeutral.dispose();
      model.dispose();
    },
  };
}
