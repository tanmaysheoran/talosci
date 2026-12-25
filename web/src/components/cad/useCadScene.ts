import React, { useEffect } from "react";
import * as THREE from "three";
import type { ThemeSpec } from "../../themes";
import type { ProbeInfo, CadScene } from "./Viewport3D";
import {
  addStudioLights,
  createProbeScheduler,
  createViewportRig,
  disposeGroup,
  faceAverage,
  raycastMesh,
  stepCameraAnim,
  type CameraPreset,
} from "./three/studio";

interface Options {
  mountRef: React.RefObject<HTMLDivElement | null>;
  setWebglError: React.Dispatch<React.SetStateAction<string | null>>;
  theme: ThemeSpec;
  sceneCtxRef: React.RefObject<CadScene | null>;
  setProbe: React.Dispatch<React.SetStateAction<ProbeInfo | null>>;
  activeFieldMetaRef: React.RefObject<{ label: string; unit: string } | null>;
  onPinPointRef: React.RefObject<((point: [number, number, number]) => void) | undefined>;
  moveCameraToPreset: (preset: CameraPreset) => void;
  hasMesh: boolean;
}

export function useCadScene({
  mountRef,
  setWebglError,
  theme,
  sceneCtxRef,
  setProbe,
  activeFieldMetaRef,
  onPinPointRef,
  moveCameraToPreset,
  hasMesh,
}: Options) {
  useEffect(() => {
    const container = mountRef.current;
    if (!container) return;

    setWebglError(null);
    let rig;
    try {
      rig = createViewportRig(container, theme, true);
    } catch (err) {
      setWebglError(err instanceof Error ? err.message : "WebGL unavailable");
      return;
    }

    const { renderer, camera, controls, probeGeom, probeMat, probeMarker } = rig;
    const scene = new THREE.Scene();
    const { hemi, keyLight, fillLight } = addStudioLights(scene, theme);
    const rootGroup = new THREE.Group();
    scene.add(rootGroup);
    scene.add(probeMarker);

    const ctx: CadScene = {
      renderer,
      scene,
      camera,
      controls,
      hemi,
      keyLight,
      fillLight,
      rootGroup,
      headSolid: null,
      headWire: null,
      baseSolid: null,
      baseWire: null,
      fieldSurfaceMesh: null,
      fieldSurfaceValues: null,
      fieldSliceMeshes: [],
      legalityLines: [],
      gridHelper: null,
      probeMarker,
      headVertexDevs: null,
      headHeatColors: null,
      headSourceColors: null,
      baseSourceColors: null,
      framedKey: null,
      center: new THREE.Vector3(200, 0, 700),
      radius: 600,
      minZ: 500,
      animTarget: null,
    };
    sceneCtxRef.current = ctx;

    const onControlStart = () => {
      ctx.animTarget = null;
    };
    controls.addEventListener("start", onControlStart);

    const raycaster = new THREE.Raycaster();
    const pointer = new THREE.Vector2();
    let pointerDown = false;

    const activeMesh = () =>
      ctx.fieldSurfaceMesh?.visible
        ? ctx.fieldSurfaceMesh
        : ctx.headSolid?.visible
          ? ctx.headSolid
          : ctx.baseSolid?.visible
            ? ctx.baseSolid
            : null;

    const onPointerDown = () => { pointerDown = true; };
    const onPointerUp = () => { pointerDown = false; };
    const onPointerLeave = () => {
      probes.cancel();
      pointerDown = false;
      ctx.probeMarker.visible = false;
      setProbe(null);
    };
    const probeAt = (ev: PointerEvent) => {
      if (pointerDown) return;
      const targetMesh = activeMesh();
      const hit = targetMesh
        ? raycastMesh(ev, renderer.domElement, camera, raycaster, pointer, targetMesh)
        : null;
      if (!hit || !targetMesh) {
        ctx.probeMarker.visible = false;
        setProbe(null);
        return;
      }
      ctx.probeMarker.position.copy(hit.point);
      ctx.probeMarker.visible = true;
      const fieldVal = targetMesh === ctx.fieldSurfaceMesh
        ? faceAverage(ctx.fieldSurfaceValues, hit.face)
        : null;
      const devMm = targetMesh === ctx.headSolid
        ? faceAverage(ctx.headVertexDevs, hit.face)
        : null;
      const fMeta = activeFieldMetaRef.current;
      setProbe({
        x: hit.point.x,
        y: hit.point.y,
        z: hit.point.z,
        devMm,
        fieldVal,
        onField: targetMesh === ctx.fieldSurfaceMesh,
        fieldLabel: fMeta?.label,
        fieldUnit: fMeta?.unit,
      });
    };

    const probes = createProbeScheduler(probeAt, activeMesh);

    const onClick = (ev: MouseEvent) => {
      if (!ev.shiftKey || !onPinPointRef.current) return;
      const targetMesh = activeMesh();
      if (!targetMesh) return;
      const hit = raycastMesh(ev, renderer.domElement, camera, raycaster, pointer, targetMesh);
      if (hit) {
        const p = hit.point;
        onPinPointRef.current([
          Number(p.x.toFixed(1)),
          Number(p.y.toFixed(1)),
          Number(p.z.toFixed(1)),
        ]);
      }
    };

    const onDblClick = () => moveCameraToPreset("iso");
    renderer.domElement.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("pointerup", onPointerUp);
    renderer.domElement.addEventListener("pointermove", probes.move);
    renderer.domElement.addEventListener("pointerleave", onPointerLeave);
    renderer.domElement.addEventListener("click", onClick);
    renderer.domElement.addEventListener("dblclick", onDblClick);

    const ro = new ResizeObserver(() => {
      const w = container.clientWidth;
      const h = container.clientHeight;
      if (!w || !h) return;
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      renderer.setSize(w, h);
    });
    ro.observe(container);

    let rafId = 0;
    const renderLoop = (now: number) => {
      rafId = requestAnimationFrame(renderLoop);
      stepCameraAnim(ctx, now);
      controls.update();
      renderer.render(scene, camera);
    };
    const visibility = new IntersectionObserver(([entry]) => {
      cancelAnimationFrame(rafId);
      if (entry.isIntersecting) rafId = requestAnimationFrame(renderLoop);
    });
    visibility.observe(container);

    return () => {
      probes.cancel();
      cancelAnimationFrame(rafId);
      visibility.disconnect();
      ro.disconnect();
      controls.removeEventListener("start", onControlStart);
      renderer.domElement.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("pointerup", onPointerUp);
      renderer.domElement.removeEventListener("pointermove", probes.move);
      renderer.domElement.removeEventListener("pointerleave", onPointerLeave);
      renderer.domElement.removeEventListener("click", onClick);
      renderer.domElement.removeEventListener("dblclick", onDblClick);
      disposeGroup(rootGroup);
      controls.dispose();
      probeGeom.dispose();
      probeMat.dispose();
      renderer.dispose();
      sceneCtxRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [moveCameraToPreset, hasMesh]);
}
