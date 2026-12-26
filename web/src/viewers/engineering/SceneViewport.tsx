import { useEffect, useRef, useState, type RefObject } from "react";
import { MenuButton, type OpenMenu } from "../../components/ui/Menu";
import { centerOf, useViewportClicks } from "../../components/cad/viewportClicks";
import type { ScenePart } from "../../core/formatPreview";
import type { ThemeSpec } from "../../themes";
import type { SceneDisplay, SurfaceHit } from "./partSurface";
import { openStage, type SceneSource, type SceneStage } from "./sceneStage";

interface Props extends SceneSource {
  theme: ThemeSpec;
  display: SceneDisplay;
  stageRef: RefObject<SceneStage | null>;
  onParts: (parts: ScenePart[]) => void;
  onPick: (hit: SurfaceHit | null, toggle: boolean) => void;
  onMenu: (point: { x: number; y: number }, hit: SurfaceHit | "keyboard" | null) => void;
  onWireframe: () => void;
  viewMenu: () => OpenMenu;
}

export function SceneViewport({
  scene, glb, theme, display, stageRef, onParts, onPick, onMenu, onWireframe, viewMenu,
}: Props) {
  const mount = useRef<HTMLDivElement>(null);
  const current = useRef({ display, onParts });
  current.current = { display, onParts };
  const [state, setState] = useState<{ ready?: boolean; error?: string }>({});

  useEffect(() => {
    const container = mount.current;
    if (!container) return;
    const controller = new AbortController();
    const { signal } = controller;
    let stage: SceneStage | undefined;
    setState({});
    void openStage(container, { scene, glb }, theme, signal).then((opened) => {
      if (signal.aborted) {
        opened.dispose();
        return;
      }
      stage = stageRef.current = opened;
      opened.show(current.current.display);
      current.current.onParts(opened.parts);
      setState({ ready: true });
    }).catch((error: unknown) => {
      if (!signal.aborted) setState({ error: error instanceof Error ? error.message : String(error) });
    });
    return () => {
      controller.abort();
      stage?.dispose();
      stageRef.current = null;
    };
  }, [scene, glb, theme, stageRef]);

  useEffect(() => { stageRef.current?.show(display); }, [display, stageRef]);

  useViewportClicks(mount, {
    onClick: (event) => {
      const stage = stageRef.current;
      if (stage) onPick(stage.pick(event), event.ctrlKey || event.metaKey || event.shiftKey);
    },
    onMenu: (point) => {
      const stage = stageRef.current;
      if (!stage) return;
      if (point) onMenu({ x: point.clientX, y: point.clientY }, stage.pick(point));
      else onMenu(centerOf(mount.current!), "keyboard");
    },
  });

  return <div className="engineering-stage">
    <div className="engineering-canvas" aria-label="Engineering model" ref={mount} tabIndex={0}
      onPointerDown={(event) => event.currentTarget.focus({ preventScroll: true })} />
    {state.error && <p className="file-content" role="alert">{state.error}</p>}
    {!state.ready && !state.error && <p className="file-content" role="status">Preparing the 3D view…</p>}
    {state.ready && <div className="engineering-stage-tools" role="group" aria-label="View controls">
      <button type="button" className="btn btn-sm" aria-pressed={display.wireframe} title="Wireframe (Z)"
        onClick={onWireframe}>Wireframe</button>
      <button type="button" className="btn btn-sm" title="Fit all (Home)" onClick={() => stageRef.current?.fit()}>Fit all</button>
      <MenuButton label="View menu" build={viewMenu} />
    </div>}
  </div>;
}
