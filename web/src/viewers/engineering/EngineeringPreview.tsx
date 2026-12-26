import { useEffect, useId, useMemo, useRef, useState } from "react";
import { menuGroups, useMenu, type MenuGroup, type OpenMenu } from "../../components/ui/Menu";
import { displayItems, viewCommands, viewItems } from "../../components/cad/viewMenu";
import { COMMAND_KEYS, runViewportKey } from "../../components/cad/viewportKeys";
import type { CameraPreset } from "../../components/cad/three/views";
import { useCopy } from "../../core/copy";
import type { FormatScene, SceneField, ScenePart } from "../../core/formatPreview";
import { useSort } from "../../core/sorting";
import { useListSelection } from "../../core/useListSelection";
import type { ThemeSpec } from "../../themes";
import { previewImageUrl } from "./images";
import { FieldLegend, fieldName, PartProperties, SceneFacts } from "./Inspector";
import { Outliner } from "./Outliner";
import { outlinerOrder, SOURCE_ORDER } from "./outlinerRows";
import { partGroups, type PartCommands } from "./partActions";
import type { SurfaceHit } from "./partSurface";
import { hiddenInSource, hideOtherParts, hideParts, NO_PARTS, sameParts, showParts, UNASSIGNED } from "./partVisibility";
import type { SceneStage } from "./sceneStage";
import { SceneViewport } from "./SceneViewport";

export interface Preview {
  scene?: FormatScene;
  glb?: ArrayBuffer;
}

const NO_SCENE_PARTS: ScenePart[] = [];
const NO_FIELDS: SceneField[] = [];

function EmbeddedImage({ base64 }: { base64: string }) {
  const [image, setImage] = useState<{ url?: string; error?: string }>({});
  useEffect(() => {
    let url: string;
    try {
      url = previewImageUrl(base64);
      setImage({ url });
    } catch {
      setImage({ error: "The embedded PNG is invalid or exceeds the image limit." });
      return;
    }
    return () => URL.revokeObjectURL(url);
  }, [base64]);
  if (image.error) return <p role="alert">{image.error}</p>;
  return image.url ? <img className="snapshot-image engineering-image" src={image.url} alt="Embedded snapshot preview"
    onError={() => setImage({ error: "The embedded PNG could not be decoded." })} /> : null;
}

function readFace(picked: SurfaceHit | null, chosen: readonly number[], parts: readonly ScenePart[]): number | null {
  if (picked && (picked.part === UNASSIGNED ? !chosen.length : chosen.includes(picked.part))) return picked.face;
  const only = chosen.length === 1 ? parts[chosen[0]] : undefined;
  return only?.triangle_count ? only.first_triangle : null;
}

export function EngineeringPreview({ preview: { scene, glb }, theme }: { preview: Preview; theme: ThemeSpec }) {
  const displayLabel = useId();
  const stage = useRef<SceneStage | null>(null);
  const menu = useMenu();
  const copy = useCopy();
  const [glbParts, setGlbParts] = useState(NO_SCENE_PARTS);
  const [query, setQuery] = useState("");
  const [picked, setPicked] = useState<SurfaceHit | null>(null);
  const [revealed, setRevealed] = useState<{ part: number } | null>(null);
  const [savedHidden] = useState(() => glb ? NO_PARTS : hiddenInSource(scene?.objects ?? NO_SCENE_PARTS));
  const [hidden, setHidden] = useState(savedHidden);
  const [mode, setMode] = useState("original");
  const [wireframe, setWireframe] = useState(false);
  const { sort, toggle: onSort } = useSort("scene-parts", SOURCE_ORDER);

  const parts = glb ? glbParts : scene?.objects ?? NO_SCENE_PARTS;
  const hasSurface = Boolean(glb || scene?.geometry);
  const hasOriginal = Boolean(glb || scene?.geometry?.vertex_colors);
  const hasUnassigned = useMemo(() => !glb && Boolean(scene?.geometry)
    && parts.reduce((left, part) => left - part.triangle_count, scene!.geometry!.indices.length / 3) > 0, [glb, scene, parts]);
  const fields = glb ? NO_FIELDS : scene?.fields ?? NO_FIELDS;
  const field = mode.startsWith("field-") ? fields[Number(mode.slice(6))] : undefined;

  const order = useMemo(() => outlinerOrder(parts, query, sort), [parts, query, sort]);
  const ids = useMemo(() => order.map(String), [order]);
  const selection = useListSelection(ids, {
    onOpen: (id) => commands.focus(selected.has(Number(id)) ? chosen : [Number(id)]),
    onMenu: (id, element) => menu.openFrom(element, menuFor(Number(id))),
  });
  const selected = useMemo(() => new Set([...selection.selected].map(Number)), [selection.selected]);
  const chosen = useMemo(() => [...selected].sort((a, b) => a - b), [selected]);
  const display = useMemo(
    () => ({ field, original: mode === "original", wireframe, hidden, selected }),
    [field, mode, wireframe, hidden, selected],
  );

  const commands: PartCommands = {
    focus: (list) => stage.current?.focus(list),
    copy,
    setHidden: (change) => setHidden((current) => {
      if (change === "none") return NO_PARTS;
      if ("hide" in change) return hideParts(current, change.hide);
      if ("show" in change) return showParts(current, change.show);
      return hideOtherParts(parts.length, change.only);
    }),
  };
  const toggleWireframe = () => setWireframe((value) => !value);
  const look = (preset: CameraPreset) => stage.current?.look(preset);
  const fit = () => stage.current?.fit();
  const viewGroups = (): MenuGroup[] => [
    viewItems({ fit, look }),
    displayItems([{ id: "wireframe", label: "Wireframe", hint: COMMAND_KEYS.wireframe, checked: wireframe, onToggle: toggleWireframe }]),
  ];
  const menuOf = (list: number[], extra: MenuGroup[] = []): OpenMenu => ({
    label: list.length === 1 ? parts[list[0]].name : `${list.length} parts`,
    items: menuGroups(...partGroups({ parts, chosen: list, hidden, hasSurface, hasUnassigned }, commands), ...extra),
  });
  const viewMenu = (): OpenMenu => ({ label: "View", items: menuGroups(...viewGroups()) });
  const menuFor = (part: number) => menuOf(selection.selectForMenu(String(part)).map(Number));

  const reveal = (part: number) => {
    if (!order.includes(part)) setQuery("");
    setRevealed({ part });
  };
  const pick = (hit: SurfaceHit | null, toggle: boolean) => {
    setPicked(hit);
    if (!toggle) selection.clear();
    if (!hit || hit.part === UNASSIGNED) return;
    selection.toggle(String(hit.part));
    reveal(hit.part);
  };
  const openCanvasMenu = (point: { x: number; y: number }, hit: SurfaceHit | "keyboard" | null) => {
    if (hit === "keyboard") {
      menu.openAt(point, chosen.length ? menuOf(chosen, viewGroups()) : viewMenu());
    } else if (!hit || hit.part === UNASSIGNED) {
      menu.openAt(point, viewMenu());
    } else {
      const list = selected.has(hit.part) ? chosen : [hit.part];
      if (list !== chosen) pick(hit, false);
      menu.openAt(point, menuOf(list, viewGroups()));
    }
  };
  const run = (id: string) => () => {
    const action = partGroups({ parts, chosen, hidden, hasSurface, hasUnassigned }, commands).flat().find((item) => item && item.id === id);
    if (chosen.length && action && !action.disabled) void action.onSelect();
  };

  return <>
    <div className="engineering-layout" onKeyDown={(event) => hasSurface && runViewportKey(event, {
      ...viewCommands({ fit, look }),
      focus: () => chosen.length ? commands.focus(chosen) : fit(),
      hide: run("hide"),
      hideOthers: run("hide-others"),
      showAll: () => commands.setHidden("none"),
      wireframe: toggleWireframe,
      deselect: selection.clear,
    })}>
      {hasSurface
        ? <SceneViewport scene={scene} glb={glb} display={display} stageRef={stage} theme={theme}
          onParts={setGlbParts} onPick={pick} onMenu={openCanvasMenu} onWireframe={toggleWireframe} viewMenu={viewMenu} />
        : scene?.image_png ? <EmbeddedImage base64={scene.image_png} /> : null}
      <aside className="engineering-inspector" aria-label="Scene inspector">
        {parts.length > 0 && <Outliner parts={parts} order={order} selection={selection} hidden={hidden} hiddenAsSaved={sameParts(hidden, savedHidden)} hasSurface={hasSurface}
          query={query} onQuery={setQuery} sort={sort} onSort={onSort} revealed={revealed} menuFor={menuFor}
          onFocusPart={(part) => commands.focus([part])}
          onToggleHidden={(part) => commands.setHidden(hidden.has(part) ? { show: [part] } : { hide: [part] })}
          onShowAll={() => commands.setHidden("none")} />}
        <div className="engineering-details">
          {chosen.length > 0 && <PartProperties parts={parts} chosen={chosen} />}
          {(hasOriginal || fields.length > 0) && <label><span id={displayLabel}>Surface display</span>
            <select aria-labelledby={displayLabel} className="ref-select" value={mode} onChange={(event) => setMode(event.target.value)}>
              <option value="original">{glb ? "Original materials" : hasOriginal ? "Original colors" : "Surface"}</option>
              {hasOriginal && <option value="neutral">Neutral</option>}
              {fields.map((item, index) => <option key={index} value={`field-${index}`}>{fieldName(item)}</option>)}
            </select>
          </label>}
          {field && scene && <FieldLegend field={field} scene={scene} face={readFace(picked, chosen, parts)} />}
          <SceneFacts scene={scene} linked={Boolean(glb)} />
        </div>
      </aside>
    </div>
    {Boolean(scene?.warnings.length) && <ul className="engineering-warnings" aria-label="Scene limitations">
      {scene!.warnings.map((warning, index) => <li key={index}>{warning}</li>)}
    </ul>}
  </>;
}
