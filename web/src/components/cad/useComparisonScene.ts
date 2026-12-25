import React, { useEffect } from "react";
import * as THREE from "three";
import type { ThemeSpec } from "../../themes";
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
import { applyPaneAspect, comparisonPaneAspect, type ProbeInfo, type CompareSceneCtx } from "./three/comparison";
import type { ModelCompareMode } from "./ModelCompareViewport";

interface Options {
  mountRef: React.RefObject<HTMLDivElement | null>;
  setWebglError: React.Dispatch<React.SetStateAction<string | null>>;
  theme: ThemeSpec;
  ctxRef: React.RefObject<CompareSceneCtx | null>;
  setProbe: React.Dispatch<React.SetStateAction<ProbeInfo | null>>;
  modeRef: React.RefObject<ModelCompareMode>;
  moveCameraToPreset: (preset: CameraPreset) => void;
  hasBothRef: React.RefObject<boolean>;
  hasHeadRef: React.RefObject<boolean>;
  swipeRef: React.RefObject<number>;
  onionRef: React.RefObject<number>;
  hasAny: boolean;
}

export function useComparisonScene({
  mountRef,
  setWebglError,
  theme,
  ctxRef,
  setProbe,
  modeRef,
  moveCameraToPreset,
  hasBothRef,
  hasHeadRef,
  swipeRef,
  onionRef,
  hasAny,
}: Options) {
  useEffect(() => {
    const container = mountRef.current;
    if (!container) return;

    setWebglError(null);
    let rig;
    try {
      rig = createViewportRig(container, theme, false);
    } catch (err) {
      setWebglError(err instanceof Error ? err.message : "WebGL unavailable");
      return;
    }

    const { renderer, camera, controls, probeGeom, probeMat, probeMarker } = rig;
    const baseScene = new THREE.Scene();
    const headScene = new THREE.Scene();
    const baseLights = addStudioLights(baseScene, theme);
    const headLights = addStudioLights(headScene, theme);
    const baseGroup = new THREE.Group();
    const headGroup = new THREE.Group();
    baseScene.add(baseGroup);
    headScene.add(headGroup);
    headScene.add(probeMarker);
    const size = new THREE.Vector2();
    const isSplit = () => hasBothRef.current && modeRef.current === "side";

    const ctx: CompareSceneCtx = {
      renderer,
      camera,
      controls,
      baseScene,
      headScene,
      baseLights,
      headLights,
      baseGroup,
      headGroup,
      baseSolid: null,
      baseWire: null,
      baseGrid: null,
      headSolid: null,
      headWire: null,
      baseGhostWire: null,
      headGrid: null,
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
      presetView: null,
      paneAspect: () => {
        renderer.getSize(size);
        return comparisonPaneAspect(size.x, size.y, isSplit());
      },
    };
    ctxRef.current = ctx;

    const onControlStart = () => { ctx.animTarget = null; };
    controls.addEventListener("start", onControlStart);

    const raycaster = new THREE.Raycaster();
    const pointer = new THREE.Vector2();
    let pointerDown = false;
    const onPointerDown = () => { pointerDown = true; };
    const onPointerUp = () => { pointerDown = false; };
    const onPointerLeave = () => {
      probes.cancel();
      pointerDown = false;
      ctx.probeMarker.visible = false;
      setProbe(null);
    };
    const probeAt = (ev: PointerEvent) => {
      if (pointerDown || modeRef.current !== "diff" || !ctx.headSolid) {
        if (ctx.probeMarker.visible) {
          ctx.probeMarker.visible = false;
          setProbe(null);
        }
        return;
      }
      const hit = raycastMesh(ev, renderer.domElement, camera, raycaster, pointer, ctx.headSolid);
      if (hit) {
        ctx.probeMarker.position.copy(hit.point);
        ctx.probeMarker.visible = true;
        setProbe({
          x: hit.point.x,
          y: hit.point.y,
          z: hit.point.z,
          devMm: faceAverage(ctx.headVertexDevs, hit.face),
        });
      } else {
        ctx.probeMarker.visible = false;
        setProbe(null);
      }
    };

    const probes = createProbeScheduler(probeAt, () => (modeRef.current === "diff" ? ctx.headSolid : null));

    const onDblClick = () => moveCameraToPreset("iso");
    renderer.domElement.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("pointerup", onPointerUp);
    renderer.domElement.addEventListener("pointermove", probes.move);
    renderer.domElement.addEventListener("pointerleave", onPointerLeave);
    renderer.domElement.addEventListener("dblclick", onDblClick);

    const ro = new ResizeObserver(() => {
      const w = container.clientWidth;
      const h = container.clientHeight;
      if (w && h) renderer.setSize(w, h);
    });
    ro.observe(container);

    let rafId = 0;
    const renderLoop = (now: number) => {
      rafId = requestAnimationFrame(renderLoop);
      applyPaneAspect(ctx, ctx.paneAspect());
      stepCameraAnim(ctx, now);
      controls.update();

      const w = Math.max(size.x, 1);
      const h = Math.max(size.y, 1);

      renderer.setScissorTest(false);
      renderer.setViewport(0, 0, w, h);
      renderer.clear(true, true, false);
      renderer.setScissorTest(true);

      const renderView = (scene: THREE.Scene, x: number, vw: number) => {
        renderer.setViewport(x, 0, vw, h);
        renderer.setScissor(x, 0, vw, h);
        renderer.render(scene, camera);
      };

      if (!hasBothRef.current) {
        renderView(hasHeadRef.current ? headScene : baseScene, 0, w);
        return;
      }

      const curMode = modeRef.current;
      if (isSplit()) {
        const half = Math.floor(w / 2);
        const rightW = Math.max(w - half, 1);
        renderView(baseScene, 0, half);
        renderView(headScene, half, rightW);
      } else if (curMode === "swipe") {
        const x = Math.round(swipeRef.current * w);
        renderer.setViewport(0, 0, w, h);
        if (x > 0) {
          renderer.setScissor(0, 0, x, h);
          renderer.render(baseScene, camera);
        }
        if (w - x > 0) {
          renderer.setScissor(x, 0, w - x, h);
          renderer.render(headScene, camera);
        }
      } else if (curMode === "onion") {
        renderer.setViewport(0, 0, w, h);
        renderer.setScissor(0, 0, w, h);
        const t = onionRef.current;
        if (1 - t > 0.01) renderer.render(baseScene, camera);
        renderer.clearDepth();
        if (t > 0.01) renderer.render(headScene, camera);
      } else {
        renderView(headScene, 0, w);
      }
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
      renderer.domElement.removeEventListener("dblclick", onDblClick);
      disposeGroup(baseGroup);
      disposeGroup(headGroup);
      controls.dispose();
      probeGeom.dispose();
      probeMat.dispose();
      renderer.dispose();
      ctxRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [moveCameraToPreset, hasAny]);
}
