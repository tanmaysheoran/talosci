const holdsStill = matchMedia("(prefers-reduced-motion: reduce)");
const seams = new WeakMap();

function createSeam(host) {
  const grip = host.querySelector("[data-grip]");
  const [low, rest, high] = host.dataset.seam.split(" ").map(Number);
  const seam = { value: rest, held: false, onmove() {} };
  let speed = 0;
  let target = rest;
  let frame = 0;
  let last = 0;
  let drag;

  const place = (value) => {
    seam.value = value;
    host.style.setProperty("--seam", value.toFixed(3));
    grip?.setAttribute("aria-valuenow", Math.round(value));
    seam.onmove();
  };

  const settle = (now) => {
    const elapsed = Math.min(0.032, (now - last) / 1000);
    last = now;
    const pull = 260 * (target - seam.value) - 32 * speed;
    speed += pull * elapsed;
    place(seam.value + speed * elapsed);
    const done = Math.abs(target - seam.value) < 0.02 && Math.abs(speed) < 0.2;
    if (done) place(target);
    frame = done ? 0 : requestAnimationFrame(settle);
  };

  const stop = () => {
    cancelAnimationFrame(frame);
    frame = 0;
  };

  const take = () => {
    if (seam.held) return;
    const shown = parseFloat(getComputedStyle(host).getPropertyValue("--seam"));
    seam.held = true;
    host.classList.add("is-held");
    if (Number.isFinite(shown)) place(shown);
  };

  seam.glide = (value) => {
    target = Math.max(low, Math.min(high, value));
    if (holdsStill.matches) return place(target);
    if (frame) return undefined;
    last = performance.now();
    frame = requestAnimationFrame(settle);
    return undefined;
  };

  seam.jump = (value) => {
    seam.held = true;
    host.classList.add("is-held");
    place(value);
  };

  seam.follow = (value) => {
    if (!seam.held) place(Math.max(low, Math.min(high, value)));
  };

  if (!grip) return seam;

  const resist = (value) => {
    const edge = Math.max(low, Math.min(high, value));
    const past = value - edge;
    return edge + past * 0.55 * 12 / (12 + 0.55 * Math.abs(past));
  };

  grip.addEventListener("pointerdown", (event) => {
    if (event.button > 0 || drag) return;
    event.preventDefault();
    take();
    stop();
    grip.setPointerCapture(event.pointerId);
    grip.focus({ preventScroll: true });
    drag = { id: event.pointerId, from: seam.value, x: event.clientX, width: host.clientWidth, trail: [] };
    speed = 0;
  });

  grip.addEventListener("pointermove", (event) => {
    if (event.pointerId !== drag?.id) return;
    const value = drag.from + (event.clientX - drag.x) / drag.width * 100;
    drag.trail.push([event.timeStamp, value]);
    drag.trail = drag.trail.filter(([time]) => event.timeStamp - time < 80);
    place(resist(value));
  });

  const release = (event) => {
    if (event.pointerId !== drag?.id) return;
    const [first] = drag.trail;
    const latest = drag.trail.at(-1);
    const span = first ? latest[0] - first[0] : 0;
    const flung = span > 0 && event.timeStamp - latest[0] < 60 && event.type === "pointerup";
    speed = flung ? (latest[1] - first[1]) / span * 1000 : 0;
    drag = undefined;
    seam.glide(seam.value + speed * 0.12);
  };
  grip.addEventListener("pointerup", release);
  grip.addEventListener("pointercancel", release);

  grip.addEventListener("keydown", (event) => {
    const step = event.shiftKey ? 10 : 2;
    const next = {
      ArrowLeft: seam.value - step,
      ArrowDown: seam.value - step,
      ArrowRight: seam.value + step,
      ArrowUp: seam.value + step,
      Home: low,
      End: high,
    }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    take();
    stop();
    place(Math.max(low, Math.min(high, next)));
  });

  return seam;
}

export function seamOf(host) {
  if (!seams.has(host)) seams.set(host, createSeam(host));
  return seams.get(host);
}

document.querySelectorAll("[data-seam]").forEach(seamOf);

document.querySelectorAll("[data-lean]").forEach((host) => {
  if (!matchMedia("(hover: hover) and (pointer: fine)").matches || holdsStill.matches) return;
  const seam = seamOf(host);
  host.addEventListener("pointermove", (event) => seam.glide(event.clientX / host.clientWidth * 100));
  host.addEventListener("pointerleave", () => seam.glide(50));
});

document.querySelectorAll("[data-travel]").forEach((host) => {
  if (holdsStill.matches || !matchMedia("(min-width: 941px)").matches) return;
  const seam = seamOf(host);
  const [, rest, high] = host.dataset.seam.split(" ").map(Number);
  let queued = 0;
  const travel = () => {
    queued = 0;
    const box = host.getBoundingClientRect();
    const seen = 1 - Math.max(0, Math.min(1, box.top / (innerHeight * 0.8)));
    seam.follow(high - (high - rest) * seen * seen * (3 - 2 * seen));
  };
  const onScroll = () => {
    if (seam.held) removeEventListener("scroll", onScroll);
    else queued ||= requestAnimationFrame(travel);
  };
  addEventListener("scroll", onScroll, { passive: true });
  travel();
});
