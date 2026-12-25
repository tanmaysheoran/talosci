import { createView } from "./view.js";
import { seamOf } from "./seam.js";

const canHover = matchMedia("(hover: hover)").matches;
const holdsStill = matchMedia("(prefers-reduced-motion: reduce)");
const savesData = navigator.connection?.saveData === true;

function setUp(stage) {
  const viewer = stage.closest("[data-viewer]");
  const button = viewer.querySelector("[data-rotate]");
  const label = button.querySelector("span");
  const seam = seamOf(viewer);
  const turn = { yaw: 0, pitch: 0, zoom: 1, spin: 0 };
  const pinch = new Map();
  let view;
  let opening;
  let drag;

  const current = () => stage.querySelector("[data-image]:not([hidden])");

  const open = () => {
    opening ??= createView(stage, turn, () => seam.value / 100 * viewer.clientWidth - stage.offsetLeft).then((created) => {
      view = created;
      return view.show(current());
    }).catch(() => {
      stage.classList.add("stage--still");
      button.hidden = true;
      throw new Error("3D view unavailable");
    });
    return opening;
  };

  const start = () => {
    if (!stage.classList.contains("is-live")) label.textContent = "Loading 3D…";
    return open().then(() => {
      stage.classList.add("is-live");
      label.textContent = "Reset view";
      view.draw();
    }, () => {});
  };

  const spread = () => {
    const [a, b] = [...pinch.values()];
    return Math.hypot(a.x - b.x, a.y - b.y);
  };

  const move = (yaw, pitch) => {
    turn.yaw += yaw;
    turn.pitch = Math.max(-1.1, Math.min(1.1, turn.pitch + pitch));
    view?.draw();
  };

  const zoomBy = (factor) => {
    turn.zoom = Math.max(0.7, Math.min(3, turn.zoom * factor));
    view?.draw();
  };

  stage.addEventListener("pointerdown", (event) => {
    if (event.button > 0 || stage.classList.contains("stage--still")) return;
    pinch.set(event.pointerId, { x: event.clientX, y: event.clientY });
    stage.setPointerCapture(event.pointerId);
    turn.spin = 0;
    drag = pinch.size === 1 ? { x: event.clientX, y: event.clientY, time: event.timeStamp } : undefined;
    stage.classList.add("is-dragging");
    start();
  });

  stage.addEventListener("pointermove", (event) => {
    if (!pinch.has(event.pointerId)) return;
    const before = pinch.size === 2 ? spread() : 0;
    pinch.set(event.pointerId, { x: event.clientX, y: event.clientY });
    if (before) zoomBy(spread() / before);
    if (!drag) return;
    const yaw = (event.clientX - drag.x) * 0.009;
    turn.spin = yaw / Math.max(1, event.timeStamp - drag.time);
    move(yaw, (event.clientY - drag.y) * 0.006);
    drag = { x: event.clientX, y: event.clientY, time: event.timeStamp };
  });

  const release = (event) => {
    if (!pinch.delete(event.pointerId)) return;
    if (!drag || holdsStill.matches || event.type === "pointercancel" || event.timeStamp - drag.time > 60) turn.spin = 0;
    drag = undefined;
    if (!pinch.size) stage.classList.remove("is-dragging");
    view?.draw();
  };
  stage.addEventListener("pointerup", release);
  stage.addEventListener("pointercancel", release);

  stage.addEventListener("wheel", (event) => {
    if (!event.ctrlKey || !view) return;
    event.preventDefault();
    zoomBy(Math.exp(-event.deltaY * 0.01));
  }, { passive: false });

  stage.addEventListener("keydown", (event) => {
    if (event.target !== view?.canvas) return;
    const keys = {
      ArrowLeft: () => move(-0.15, 0),
      ArrowRight: () => move(0.15, 0),
      ArrowUp: () => move(0, -0.1),
      ArrowDown: () => move(0, 0.1),
      "+": () => zoomBy(1.15),
      "=": () => zoomBy(1.15),
      "-": () => zoomBy(1 / 1.15),
    };
    if (!keys[event.key]) return;
    event.preventDefault();
    keys[event.key]();
  });

  button.addEventListener("click", () => {
    if (stage.classList.contains("is-live")) {
      Object.assign(turn, { yaw: 0, pitch: 0, zoom: 1, spin: 0 });
      view.draw();
    } else {
      start().then(() => view?.canvas.focus({ preventScroll: true }));
    }
  });

  seam.onmove = () => view?.draw();
  viewer.addEventListener("versionchange", () => {
    if (view) view.show(current()).catch(() => stage.classList.remove("is-live"));
  });

  button.hidden = false;
  if (canHover && !savesData) stage.addEventListener("pointerenter", () => open().catch(() => {}), { once: true });
}

document.querySelectorAll("[data-scene]").forEach(setUp);
