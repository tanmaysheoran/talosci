// W12 / 2021 — open CAD assembly explorer.
// Bundled to ./bundle.js. Expects w12.glb and parts.json next to index.html.
import {
  Box3,
  Color,
  DirectionalLight,
  DoubleSide,
  Group,
  MathUtils,
  Matrix3,
  Matrix4,
  Mesh,
  MeshBasicMaterial,
  MeshPhysicalMaterial,
  NeutralToneMapping,
  OrthographicCamera,
  PerspectiveCamera,
  PlaneGeometry,
  PMREMGenerator,
  Raycaster,
  Scene,
  ShaderMaterial,
  Spherical,
  UniformsUtils,
  Vector2,
  Vector3,
  WebGLRenderTarget,
  WebGLRenderer,
} from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { RoomEnvironment } from 'three/addons/environments/RoomEnvironment.js';
import { HorizontalBlurShader } from 'three/addons/shaders/HorizontalBlurShader.js';
import { VerticalBlurShader } from 'three/addons/shaders/VerticalBlurShader.js';

/* --------------------------------------------------------------------------
   Configuration
   -------------------------------------------------------------------------- */
const ASSETS = { glb: 'w12.glb', parts: 'parts.json' };

const GROUPS = [
  ['body', 'Body'],
  ['cockpit', 'Cockpit'],
  ['floor', 'Floor'],
  ['turning_vanes', 'Turning vanes'],
  ['front_wing', 'Front wing'],
  ['rear_wing', 'Rear wing'],
  ['wheels', 'Wheels'],
  ['brakes', 'Brakes'],
  ['suspension', 'Suspension'],
];

// Explode offsets at 100%, in viewer space (metres, Y up, nose toward -X,
// lateral along Z). `lat` pushes each part away from the centreline;
// `spread` separates parts within a group.
const EXPLODE = {
  body: { v: [0, 0.42, 0], lat: 0.06, spread: 0.22 },
  cockpit: { v: [0, 0.8, 0], lat: 0, spread: 0.15 },
  floor: { v: [0, 0, 0], lat: 0, spread: 0.08 },
  turning_vanes: { v: [-0.18, 0.06, 0], lat: 0.3, spread: 0.2 },
  front_wing: { v: [-0.78, 0.04, 0], lat: 0.08, spread: 0.18 },
  rear_wing: { v: [0.7, 0.34, 0], lat: 0, spread: 0.18 },
  wheels: { v: [0, 0, 0], lat: 0.62, spread: 0 },
  brakes: { v: [0, 0, 0], lat: 0.38, spread: 0 },
  suspension: { v: [0, 0.1, 0], lat: 0.2, spread: 0.12 },
};
const EXPLODE_FALLBACK = { v: [0, 0.2, 0], lat: 0.2, spread: 0.25 };

// Camera presets as spherical angles around the target (theta 0 = +Z side,
// -PI/2 = nose-on). Distance is fitted to the visible parts.
const VIEWS = {
  hero: { theta: -0.9, phi: 1.2, margin: 0.95 },
  front: { theta: -Math.PI / 2, phi: 1.42, margin: 0.86 },
  side: { theta: 0, phi: 1.5, margin: 0.92 },
  top: { theta: 0, phi: 0.0001, margin: 0.9 },
  rear: { theta: Math.PI / 2, phi: 1.3, margin: 0.86 },
};
const VIEW_KEYS = { 1: 'hero', 2: 'front', 3: 'side', 4: 'top', 5: 'rear' };

const LOOK = {
  fov: 30,
  exposure: 1.0,
  envIntensity: 1.0,
  envRotationY: 0,
  key: 1.3,
  fill: 0.35,
  hover: { color: new Color(0x4d8dff), intensity: 0.2 },
  selected: { color: new Color(0x2f7bff), intensity: 0.55 },
};

const SHADOW = { height: 0.55, darkness: 1.2, opacity: 0.9, blur: 4, resolution: 1024 };

const ABBR = { fl: 'FL', fr: 'FR', rl: 'RL', rr: 'RR', lh: 'LH', rh: 'RH', l: 'L', r: 'R', drs: 'DRS' };

/* --------------------------------------------------------------------------
   Helpers
   -------------------------------------------------------------------------- */
const TAU = Math.PI * 2;
const UP = new Vector3(0, 1, 0);

function humanize(id) {
  const words = String(id).split(/[_\s]+/).filter(Boolean).map((w) => ABBR[w] || w);
  const s = words.join(' ');
  return s.charAt(0).toUpperCase() + s.slice(1);
}

function formatBytes(n) {
  if (n >= 1e9) return (n / 1e9).toFixed(1) + ' GB';
  if (n >= 1e6) return (n / 1e6).toFixed(1) + ' MB';
  return Math.max(1, Math.round(n / 1e3)) + ' KB';
}

function el(tag, attrs, ...children) {
  const node = document.createElement(tag);
  if (attrs) for (const [k, v] of Object.entries(attrs)) if (v !== false && v != null) node.setAttribute(k, v === true ? '' : v);
  for (const c of children) if (c != null) node.append(c);
  return node;
}

function svg(markup, viewBox = '0 0 16 16') {
  const t = document.createElement('template');
  t.innerHTML = `<svg viewBox="${viewBox}" aria-hidden="true" focusable="false">${markup}</svg>`;
  return t.content.firstChild;
}

const ICON_CHEVRON = '<path d="M4.5 2.5 8 6l-3.5 3.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>';
const ICON_EYE =
  '<path d="M1.5 8s2.4-4.5 6.5-4.5S14.5 8 14.5 8s-2.4 4.5-6.5 4.5S1.5 8 1.5 8Z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"/>' +
  '<circle cx="8" cy="8" r="2" fill="none" stroke="currentColor" stroke-width="1.3"/>' +
  '<path class="x-slash" d="M2.5 13.5 13.5 2.5" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>';

function easeInOut(t) {
  return t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2;
}
function easeOut(t) {
  return 1 - Math.pow(1 - t, 3);
}

function hasWebGL2() {
  try {
    const c = document.createElement('canvas');
    return !!(window.WebGL2RenderingContext && c.getContext('webgl2'));
  } catch {
    return false;
  }
}

function tokens(s) {
  return String(s || '').toLowerCase().split(/[^a-z0-9]+/).filter(Boolean);
}

// Tuned studio materials keyed by the material names in parts.json.
function libraryMaterial(key) {
  const t = tokens(key);
  const has = (...w) => t.some((x) => w.some((p) => x.startsWith(p)));
  const P = (o) => new MeshPhysicalMaterial(o);
  let m = null;
  if (has('carbon', 'cfrp')) m = P({ color: 0x17191c, metalness: 0.2, roughness: 0.42, clearcoat: 0.75, clearcoatRoughness: 0.14 });
  else if (has('teal', 'petronas', 'turquoise', 'cyan', 'green')) m = P({ color: 0x00a19b, metalness: 0.05, roughness: 0.3, clearcoat: 1, clearcoatRoughness: 0.06 });
  else if (has('graphite', 'gunmetal', 'anthracite', 'grey', 'gray')) m = P({ color: 0x34373c, metalness: 0.45, roughness: 0.42, clearcoat: 0.3, clearcoatRoughness: 0.25 });
  else if (has('rubber', 'tyre', 'tire')) m = P({ color: 0x1b1c1e, metalness: 0, roughness: 0.86 });
  else if (has('chrome', 'mirror')) m = P({ color: 0xe6e8eb, metalness: 1, roughness: 0.08 });
  else if (has('silver', 'alumin', 'steel', 'titan', 'metal', 'nickel')) m = P({ color: 0xc3c7cc, metalness: 1, roughness: 0.28 });
  else if (has('gold', 'brass', 'copper', 'bronze', 'foil')) m = P({ color: 0xc9a25a, metalness: 1, roughness: 0.3 });
  else if (has('glass', 'visor', 'lens', 'clear', 'transparent', 'smoke')) m = P({ color: 0x1b1e22, metalness: 0, roughness: 0.05, clearcoat: 1, transparent: true, opacity: 0.55, depthWrite: false });
  else if (has('white')) m = P({ color: 0xe8e9eb, metalness: 0, roughness: 0.34, clearcoat: 0.8, clearcoatRoughness: 0.08 });
  else if (has('red')) m = P({ color: 0xb3121b, metalness: 0, roughness: 0.32, clearcoat: 0.9, clearcoatRoughness: 0.08 });
  else if (has('yellow')) m = P({ color: 0xf2c200, metalness: 0, roughness: 0.32, clearcoat: 0.9, clearcoatRoughness: 0.08 });
  else if (has('black', 'paint', 'gloss', 'livery')) m = P({ color: 0x0b0c0e, metalness: 0, roughness: 0.3, clearcoat: 1, clearcoatRoughness: 0.05 });
  if (m && has('matte', 'matt', 'satin', 'flat')) {
    m.roughness = Math.min(1, m.roughness + 0.3);
    m.clearcoat = 0;
  }
  return m;
}

/* --------------------------------------------------------------------------
   Contact shadow: depth from below, blurred, re-rendered only when geometry
   moves or visibility changes.
   -------------------------------------------------------------------------- */
class ContactShadow {
  constructor(width, depth) {
    const res = SHADOW.resolution;
    const rw = res;
    const rh = Math.max(64, Math.round((res * depth) / width));
    this.rw = rw;
    this.rh = rh;
    this.rt = new WebGLRenderTarget(rw, rh);
    this.rtBlur = new WebGLRenderTarget(rw, rh);
    this.rt.texture.generateMipmaps = false;
    this.rtBlur.texture.generateMipmaps = false;

    this.group = new Group();
    const geo = new PlaneGeometry(width, depth).rotateX(Math.PI / 2);
    this.plane = new Mesh(
      geo,
      new MeshBasicMaterial({ map: this.rt.texture, transparent: true, opacity: SHADOW.opacity, depthWrite: false, toneMapped: false }),
    );
    this.plane.scale.y = -1; // face upward
    this.plane.renderOrder = 1;
    this.plane.raycast = () => {};
    this.blurPlane = new Mesh(geo);
    this.blurPlane.visible = false;
    this.blurPlane.position.y = 0.0005;

    this.camera = new OrthographicCamera(-width / 2, width / 2, depth / 2, -depth / 2, 0, SHADOW.height);
    this.camera.rotation.x = Math.PI / 2; // look up from the floor
    this.group.add(this.plane, this.blurPlane, this.camera);

    this.depthMaterial = new ShaderMaterial({
      uniforms: { darkness: { value: SHADOW.darkness } },
      vertexShader: 'void main() { gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }',
      fragmentShader:
        'uniform float darkness;\nvoid main() { gl_FragColor = vec4(0.0, 0.0, 0.0, clamp((1.0 - gl_FragCoord.z) * darkness, 0.0, 1.0)); }',
      side: DoubleSide,
    });
    const blur = (S) =>
      new ShaderMaterial({
        uniforms: UniformsUtils.clone(S.uniforms),
        vertexShader: S.vertexShader,
        fragmentShader: S.fragmentShader,
        depthTest: false,
        depthWrite: false,
      });
    this.hBlur = blur(HorizontalBlurShader);
    this.vBlur = blur(VerticalBlurShader);
    this.clear = new Color();
  }

  blur(renderer, amount) {
    const p = this.blurPlane;
    p.visible = true;
    p.material = this.hBlur;
    this.hBlur.uniforms.tDiffuse.value = this.rt.texture;
    this.hBlur.uniforms.h.value = amount / this.rw;
    renderer.setRenderTarget(this.rtBlur);
    renderer.render(p, this.camera);
    p.material = this.vBlur;
    this.vBlur.uniforms.tDiffuse.value = this.rtBlur.texture;
    this.vBlur.uniforms.v.value = amount / this.rh;
    renderer.setRenderTarget(this.rt);
    renderer.render(p, this.camera);
    p.visible = false;
  }

  update(renderer, scene) {
    scene.updateMatrixWorld();
    const prevAlpha = renderer.getClearAlpha();
    renderer.getClearColor(this.clear);
    const prevBg = scene.background;
    scene.background = null;
    this.plane.visible = false;
    scene.overrideMaterial = this.depthMaterial;
    renderer.setClearColor(0x000000, 0);
    renderer.setRenderTarget(this.rt);
    renderer.clear();
    renderer.render(scene, this.camera);
    scene.overrideMaterial = null;
    this.blur(renderer, SHADOW.blur);
    this.blur(renderer, SHADOW.blur * 0.4);
    renderer.setRenderTarget(null);
    renderer.setClearColor(this.clear, prevAlpha);
    scene.background = prevBg;
    this.plane.visible = true;
  }
}

/* --------------------------------------------------------------------------
   Explorer
   -------------------------------------------------------------------------- */
function init(root) {
  const q = (s) => root.querySelector(s);
  const stage = q('.x-stage');
  const poster = q('.x-poster');
  const viewsBar = q('.x-views');
  const bottom = q('.x-bottom');
  const statusText = q('[data-status-text]');
  const statusPct = q('[data-status-pct]');
  const progress = q('[data-progress]');
  const retryBtn = q('[data-action="retry"]');
  const hint = q('[data-hint]');
  const chip = q('[data-chip]');
  const chipName = q('[data-chip-name]');
  const chipMeta = q('[data-chip-meta]');
  const explodeLabel = q('.x-explode');
  const explodeInput = q('[data-explode]');
  const explodeOut = q('[data-explode-out]');
  const tree = q('[data-tree]');
  const showAllBtn = q('[data-action="show-all"]');
  const counts = q('[data-counts]');
  const panel = q('.x-panel');

  const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)');
  const coarse = window.matchMedia('(pointer: coarse)');
  const sizes = {};
  let retryMode = 'load';

  /* ---- status ---- */
  function setStatus(state, text, { retry = false, showProgress = false } = {}) {
    root.dataset.state = state;
    if (text) statusText.textContent = text;
    statusPct.textContent = '';
    progress.hidden = !showProgress;
    retryBtn.hidden = !retry;
  }
  function setProgress(loaded, total) {
    if (total > 0) {
      const f = Math.min(1, loaded / total);
      delete progress.dataset.indeterminate;
      progress.style.setProperty('--p', (f * 100).toFixed(1) + '%');
      statusPct.textContent = Math.round(f * 100) + '%';
    } else {
      progress.dataset.indeterminate = '';
      statusPct.textContent = loaded > 0 ? formatBytes(loaded) : '';
    }
  }
  function disablePanel(message) {
    tree.replaceChildren(el('li', { class: 'x-tree__empty' }, message));
  }

  /* ---- poster and download sizes work without WebGL ---- */
  const hidePoster = () => { poster.hidden = true; };
  if (poster.complete && poster.naturalWidth === 0) hidePoster();
  else poster.addEventListener('error', hidePoster, { once: true });

  Promise.all(
    [...root.querySelectorAll('[data-size-for]')].map(async (node) => {
      const url = node.dataset.sizeFor;
      try {
        const r = await fetch(url, { method: 'HEAD' });
        const n = Number(r.headers.get('content-length'));
        if (r.ok && n > 0) {
          sizes[url] = n;
          node.textContent = formatBytes(n);
        }
      } catch {
        /* sizes are optional */
      }
    }),
  );

  retryBtn.addEventListener('click', () => {
    if (retryMode === 'reload') window.location.reload();
    else loadModel();
  });

  if (!hasWebGL2()) {
    setStatus('fallback', 'This browser can’t show the 3D model, so here is a still render. Both downloads still work.');
    disablePanel('Interactive controls need WebGL 2.');
    return;
  }

  /* ---- renderer, scene, camera ---- */
  let renderer;
  try {
    renderer = new WebGLRenderer({ antialias: true, alpha: true, powerPreference: 'high-performance' });
  } catch (err) {
    console.error(err);
    setStatus('fallback', 'The 3D view couldn’t start on this device, so here is a still render. Both downloads still work.');
    disablePanel('Interactive controls need WebGL 2.');
    return;
  }
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
  renderer.setClearColor(0x000000, 0);
  renderer.toneMapping = NeutralToneMapping;
  renderer.toneMappingExposure = LOOK.exposure;

  const canvas = renderer.domElement;
  canvas.className = 'x-canvas';
  canvas.tabIndex = 0;
  canvas.setAttribute('role', 'img');
  canvas.setAttribute(
    'aria-label',
    'Interactive 3D model of the W12 reconstruction. Use the camera view buttons, the explode slider and the assembly list to explore it.',
  );
  poster.after(canvas);

  const scene = new Scene();
  const pmrem = new PMREMGenerator(renderer);
  scene.environment = pmrem.fromScene(new RoomEnvironment(), 0.04).texture;
  scene.environmentIntensity = LOOK.envIntensity;
  scene.environmentRotation.y = LOOK.envRotationY;
  pmrem.dispose();

  const key = new DirectionalLight(0xffffff, LOOK.key);
  key.position.set(-4, 7, 3);
  const fill = new DirectionalLight(0xf2f5ff, LOOK.fill);
  fill.position.set(5, 3, -4);
  scene.add(key, fill);

  const camera = new PerspectiveCamera(LOOK.fov, 1, 0.05, 80);
  camera.position.set(-4, 2, 4);

  const controls = new OrbitControls(camera, canvas);
  controls.enableDamping = true;
  controls.dampingFactor = 0.08;
  controls.rotateSpeed = 0.8;
  controls.zoomToCursor = true;
  controls.minDistance = 0.35;
  controls.maxDistance = 22;
  controls.maxPolarAngle = Math.PI; // allow inspection of the diffuser and plank
  controls.listenToKeyEvents(canvas);

  /* ---- model state ---- */
  const parts = [];
  const partOf = new WeakMap(); // mesh -> part
  const groups = new Map();
  let model = null;
  let pickables = [];
  let selected = null;
  let hovered = null;
  let explode = 0;
  let explodeTarget = 0;
  const fullBox = new Box3();
  let shadow = null;
  let shadowDirty = true;
  let tween = null;
  let raf = 0;
  let lastNow = 0;
  let firstFrame = false;

  /* ---- render loop (on demand) ---- */
  function invalidate() {
    if (!raf) raf = requestAnimationFrame(frame);
  }
  let interacting = false;
  controls.addEventListener('change', () => {
    if (interacting) setView(null);
    invalidate();
  });
  controls.addEventListener('start', () => {
    interacting = true;
    if (tween) {
      tween = null;
      controls.enableDamping = true;
    }
  });
  controls.addEventListener('end', () => {
    interacting = false;
  });

  function frame(now) {
    raf = 0;
    const dt = Math.min(0.05, lastNow ? (now - lastNow) / 1000 : 0.016);
    lastNow = now;
    let busy = false;
    if (tween) busy = stepTween(now) || busy;
    if (stepExplode(dt)) busy = true;
    if (controls.update()) busy = true;
    if (hoverPoint) updateHover();
    if (shadow && shadowDirty) {
      shadow.update(renderer, scene);
      shadowDirty = false;
    }
    if (shadow) shadow.plane.visible = camera.position.y > 0;
    renderer.render(scene, camera);
    if (!firstFrame && model) {
      firstFrame = true;
      root.dataset.state = 'ready';
    }
    if (busy) invalidate();
    else lastNow = 0;
  }

  function resize() {
    const w = stage.clientWidth;
    const h = stage.clientHeight;
    if (!w || !h) return;
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    camera.updateProjectionMatrix();
    const preset = viewsBar.querySelector('[data-view][aria-pressed="true"]');
    if (firstFrame && preset) goView(preset.dataset.view, { ms: 0 });
    invalidate();
  }
  new ResizeObserver(resize).observe(stage);
  resize();

  canvas.addEventListener('webglcontextlost', (e) => {
    e.preventDefault();
    retryMode = 'reload';
    setStatus('error', 'The 3D view stopped because the graphics context was lost.', { retry: true });
  });

  /* ---- loading ---- */
  function loadParts() {
    return fetch(ASSETS.parts)
      .then((r) => (r.ok ? r.json() : null))
      .catch(() => null);
  }
  function loadGLB() {
    const loader = new GLTFLoader();
    return new Promise((resolve, reject) => {
      loader.load(
        ASSETS.glb,
        resolve,
        (e) => setProgress(e.loaded, e.lengthComputable && e.total ? e.total : sizes[ASSETS.glb] || 0),
        reject,
      );
    });
  }

  async function loadModel() {
    retryMode = 'load';
    setStatus('loading', 'Loading the 3D model…', { showProgress: true });
    setProgress(0, sizes[ASSETS.glb] || 0);
    try {
      const [meta, gltf] = await Promise.all([loadParts(), loadGLB()]);
      build(gltf.scene, meta);
      reveal();
    } catch (err) {
      console.error(err);
      if (model) retryMode = 'reload';
      setStatus('error', 'The 3D model couldn’t be loaded. The still render and both downloads are still available.', { retry: true });
    }
  }

  /* ---- build ---- */
  const libCache = new Map();
  function materialFor(key, src) {
    if (src && (src.map || src.vertexColors)) return src.clone();
    if (!libCache.has(key)) libCache.set(key, libraryMaterial(key));
    const lib = libCache.get(key);
    const m = lib ? lib.clone() : src ? src.clone() : new MeshPhysicalMaterial({ color: 0x2a2d31, roughness: 0.5 });
    if (src) {
      m.side = src.side;
      m.name = src.name || key;
    }
    return m;
  }

  function guessGroup(name) {
    const n = String(name).toLowerCase();
    for (const [g] of GROUPS) if (n.startsWith(g)) return g;
    return 'other';
  }

  function addPart(node, meta) {
    const meshes = [];
    node.traverse((o) => {
      if (o.isMesh && !partOf.has(o)) meshes.push(o);
    });
    if (!meshes.length) return;
    const id = meta.name || node.name;
    const group = meta.group || guessGroup(id);
    const part = { id, group, material: meta.material || '', node, meshes, mats: [] };
    for (const mesh of meshes) {
      partOf.set(mesh, part);
      const key = meta.material || (Array.isArray(mesh.material) ? mesh.material[0]?.name : mesh.material?.name) || '';
      const swap = (src) => {
        const m = materialFor(key, src);
        m.userData.e0 = m.emissive ? m.emissive.clone() : null;
        m.userData.ei0 = m.emissiveIntensity ?? 1;
        part.mats.push(m);
        return m;
      };
      mesh.material = Array.isArray(mesh.material) ? mesh.material.map(swap) : swap(mesh.material);
    }
    parts.push(part);
  }

  function build(gltfScene, meta) {
    gltfScene.updateMatrixWorld(true);
    const raw = new Box3().setFromObject(gltfScene).getSize(new Vector3());
    model = new Group();
    model.name = 'w12';
    // Source is Z up (height ≈ 0.95 m, track ≈ 2 m). Skip if a file is already Y up.
    if (!(raw.z > raw.y * 1.3)) model.rotation.x = -Math.PI / 2;
    model.add(gltfScene);
    scene.add(model);
    scene.updateMatrixWorld(true);

    const metaBy = new Map();
    if (Array.isArray(meta)) for (const m of meta) if (m && m.name) metaBy.set(m.name, m);
    gltfScene.traverse((o) => {
      if (o.name && metaBy.has(o.name)) addPart(o, metaBy.get(o.name));
    });
    let n = 0;
    gltfScene.traverse((o) => {
      if (o.isMesh && !partOf.has(o)) addPart(o, { name: o.name || `part_${++n}`, material: '' });
    });

    // Groups in canonical order, then anything unexpected.
    for (const [k, label] of GROUPS) groups.set(k, { key: k, label, parts: [], visible: true });
    for (const p of parts) {
      if (!groups.has(p.group)) groups.set(p.group, { key: p.group, label: p.group === 'other' ? 'Other' : humanize(p.group), parts: [], visible: true });
      groups.get(p.group).parts.push(p);
    }
    for (const [k, g] of groups) if (!g.parts.length) groups.delete(k);

    // Rest boxes and explode vectors.
    fullBox.makeEmpty();
    for (const p of parts) {
      p.restBox = new Box3().setFromObject(p.node);
      p.center = p.restBox.getCenter(new Vector3());
      fullBox.union(p.restBox);
    }
    const carCenter = fullBox.getCenter(new Vector3());
    const tmp = new Vector3();
    const inv = new Matrix4();
    const lin = new Matrix3();
    const explodedBox = fullBox.clone();
    for (const g of groups.values()) {
      const gb = new Box3();
      for (const p of g.parts) gb.union(p.restBox);
      const gc = gb.getCenter(new Vector3());
      const cfg = EXPLODE[g.key] || EXPLODE_FALLBACK;
      for (const p of g.parts) {
        const dz = p.center.z - carCenter.z;
        const side = Math.abs(dz) < 0.04 ? 0 : Math.sign(dz);
        const off = new Vector3(...cfg.v);
        off.z += cfg.lat * side;
        off.addScaledVector(tmp.subVectors(p.center, gc), cfg.spread);
        const clearance = p.restBox.min.y - fullBox.min.y;
        if (off.y < -clearance) off.y = -clearance;
        p.offsetWorld = off;
        inv.copy(p.node.parent.matrixWorld).invert();
        p.offsetLocal = off.clone().applyMatrix3(lin.setFromMatrix4(inv));
        p.basePos = p.node.position.clone();
        explodedBox.union(p.restBox.clone().translate(off));
      }
    }

    // Contact shadow sized for the exploded footprint.
    const es = explodedBox.getSize(new Vector3());
    const ec = explodedBox.getCenter(new Vector3());
    shadow = new ContactShadow(es.x + 1.6, es.z + 1.4);
    shadow.group.position.set(ec.x, fullBox.min.y + 0.001, ec.z);
    scene.add(shadow.group);
    shadowDirty = true;

    refreshPickables();
    buildTree();
    counts.textContent = `${groups.size} groups · ${parts.length} parts`;
    counts.hidden = false;
  }

  /* ---- assembly tree ---- */
  function buildTree() {
    tree.replaceChildren();
    for (const g of groups.values()) {
      const listId = `x-parts-${g.key}`;
      const toggle = el(
        'button',
        { type: 'button', class: 'x-grp__toggle', 'aria-expanded': 'false', 'aria-controls': listId },
        svg(ICON_CHEVRON, '0 0 12 12'),
        el('span', { class: 'x-grp__name' }, g.label),
        el('span', { class: 'x-grp__count' }, String(g.parts.length)),
      );
      const eye = el('button', { type: 'button', class: 'x-grp__eye', 'aria-pressed': 'true', 'aria-label': `Show ${g.label}`, title: 'Show or hide' }, svg(ICON_EYE));
      const iso = el('button', { type: 'button', class: 'x-grp__iso', 'aria-pressed': 'false', 'aria-label': `Isolate ${g.label}`, title: 'Show only this group' }, 'Isolate');
      const list = el('ul', { class: 'x-parts', id: listId, hidden: true });
      const prefix = g.key + '_';
      for (const p of g.parts) {
        const short = p.id.startsWith(prefix) && p.id.length > prefix.length ? p.id.slice(prefix.length) : p.id;
        p.btn = el('button', { type: 'button', class: 'x-part', 'aria-pressed': 'false', title: p.id }, humanize(short));
        p.btn.xPart = p;
        list.append(el('li', null, p.btn));
      }
      const li = el('li', { class: 'x-grp', 'data-group': g.key }, el('div', { class: 'x-grp__row' }, toggle, eye, iso), list);
      g.el = { li, toggle, eye, iso, list };
      tree.append(li);
    }
    syncTree();
  }

  function expandGroup(g, open) {
    g.el.toggle.setAttribute('aria-expanded', String(open));
    g.el.list.hidden = !open;
  }

  tree.addEventListener('click', (e) => {
    const btn = e.target.closest('button');
    if (!btn || !tree.contains(btn)) return;
    if (btn.xPart) {
      select(btn.xPart === selected ? null : btn.xPart, { fromTree: true });
      return;
    }
    const g = groups.get(btn.closest('.x-grp')?.dataset.group);
    if (!g) return;
    if (btn === g.el.toggle) expandGroup(g, g.el.list.hidden);
    else if (btn === g.el.eye) {
      g.visible = !g.visible;
      applyVisibility();
    } else if (btn === g.el.iso) isolate(g);
  });

  tree.addEventListener('dblclick', (e) => {
    const btn = e.target.closest('.x-part');
    if (btn && btn.xPart) {
      select(btn.xPart, { fromTree: true });
      frameSelection();
    }
  });

  showAllBtn.addEventListener('click', () => showAll());

  function isIsolated(g) {
    if (!g.visible) return false;
    for (const o of groups.values()) if (o !== g && o.visible) return false;
    return groups.size > 1;
  }
  function isolate(g) {
    if (isIsolated(g)) return showAll();
    for (const o of groups.values()) o.visible = o === g;
    applyVisibility();
    goView('hero', {ms: 420});
  }
  function showAll() {
    for (const g of groups.values()) g.visible = true;
    applyVisibility();
    goView('hero', {ms: 420});
  }

  function syncTree() {
    let allVisible = true;
    for (const g of groups.values()) {
      if (!g.visible) allVisible = false;
      g.el.eye.setAttribute('aria-pressed', String(g.visible));
      g.el.iso.setAttribute('aria-pressed', String(isIsolated(g)));
      g.el.li.classList.toggle('is-hidden', !g.visible);
    }
    showAllBtn.disabled = allVisible;
  }

  function applyVisibility() {
    for (const p of parts) p.node.visible = groups.get(p.group).visible;
    if (selected && !selected.node.visible) select(null);
    if (hovered && !hovered.node.visible) setHover(null);
    refreshPickables();
    syncTree();
    shadowDirty = true;
    invalidate();
  }

  function refreshPickables() {
    pickables = [];
    for (const p of parts) if (p.node.visible) pickables.push(...p.meshes);
  }

  /* ---- highlight and selection ---- */
  function paint(p) {
    if (!p) return;
    const s = p === selected ? LOOK.selected : p === hovered ? LOOK.hover : null;
    for (const m of p.mats) {
      if (!m.emissive) continue;
      if (s) {
        m.emissive.copy(s.color);
        m.emissiveIntensity = s.intensity;
      } else {
        m.emissive.copy(m.userData.e0);
        m.emissiveIntensity = m.userData.ei0;
      }
    }
  }
  function setHover(p) {
    if (p === hovered) return;
    const prev = hovered;
    hovered = p;
    paint(prev);
    paint(p);
    canvas.classList.toggle('is-hover', !!p);
    invalidate();
  }

  function select(p, { fromTree = false } = {}) {
    const prev = selected;
    selected = p;
    paint(prev);
    paint(p);
    if (prev && prev.btn) prev.btn.setAttribute('aria-pressed', 'false');
    if (p) {
      const g = groups.get(p.group);
      chipName.textContent = humanize(p.id);
      chipMeta.textContent = [p.id, g.label, p.material ? humanize(p.material) : ''].filter(Boolean).join(' · ');
      chip.hidden = false;
      hint.hidden = true;
      if (p.btn) {
        p.btn.setAttribute('aria-pressed', 'true');
        if (!fromTree) {
          expandGroup(g, true);
          revealInPanel(p.btn);
        }
      }
    } else {
      chip.hidden = true;
      hint.hidden = false;
    }
    invalidate();
  }

  // Scroll the tree row into view only when the panel is its own scroller,
  // so picking on a phone never jumps the page.
  function revealInPanel(node) {
    if (panel.scrollHeight <= panel.clientHeight + 1) return;
    const pr = panel.getBoundingClientRect();
    const nr = node.getBoundingClientRect();
    if (nr.top < pr.top + 8) panel.scrollTop += nr.top - pr.top - 48;
    else if (nr.bottom > pr.bottom - 8) panel.scrollTop += nr.bottom - pr.bottom + 48;
  }

  /* ---- picking ---- */
  const raycaster = new Raycaster();
  const ndc = new Vector2();
  let hoverPoint = null;
  let down = null;

  function pickAt(x, y) {
    if (!pickables.length) return null;
    const r = canvas.getBoundingClientRect();
    ndc.set(((x - r.left) / r.width) * 2 - 1, -((y - r.top) / r.height) * 2 + 1);
    raycaster.setFromCamera(ndc, camera);
    for (const hit of raycaster.intersectObjects(pickables, false)) {
      const p = partOf.get(hit.object);
      if (p) return p;
    }
    return null;
  }
  function updateHover() {
    const pt = hoverPoint;
    hoverPoint = null;
    setHover(pt ? pickAt(pt.x, pt.y) : null);
  }

  canvas.addEventListener('pointermove', (e) => {
    if (e.pointerType !== 'mouse' || e.buttons) return;
    hoverPoint = { x: e.clientX, y: e.clientY };
    invalidate();
  });
  canvas.addEventListener('pointerleave', () => {
    hoverPoint = null;
    setHover(null);
  });
  canvas.addEventListener('pointerdown', (e) => {
    down = e.isPrimary ? { x: e.clientX, y: e.clientY, t: performance.now() } : null;
  });
  canvas.addEventListener('pointerup', (e) => {
    if (!down || !e.isPrimary || e.button > 0) return;
    const moved = Math.hypot(e.clientX - down.x, e.clientY - down.y);
    const quick = performance.now() - down.t < 600;
    down = null;
    if (moved < 6 && quick) select(pickAt(e.clientX, e.clientY));
  });
  canvas.addEventListener('dblclick', (e) => {
    const p = pickAt(e.clientX, e.clientY);
    if (p) {
      select(p);
      frameSelection();
    }
  });

  /* ---- explode ---- */
  function setExplodeUI(v) {
    explodeInput.value = String(v);
    explodeInput.style.setProperty('--v', v + '%');
    explodeInput.setAttribute('aria-valuetext', v + ' percent');
    explodeOut.textContent = v + '%';
  }
  explodeInput.addEventListener('input', () => {
    const v = Number(explodeInput.value);
    setExplodeUI(v);
    explodeTarget = v / 100;
    const preset = viewsBar.querySelector('[data-view][aria-pressed="true"]');
    if (preset) goView(preset.dataset.view, {ms: 0});
    invalidate();
  });
  function applyExplode() {
    for (const p of parts) p.node.position.copy(p.basePos).addScaledVector(p.offsetLocal, explode);
  }
  function stepExplode(dt) {
    if (explode === explodeTarget) return false;
    const k = reduceMotion.matches ? 1 : 1 - Math.exp(-dt * 10);
    explode += (explodeTarget - explode) * k;
    if (Math.abs(explodeTarget - explode) < 5e-4) explode = explodeTarget;
    applyExplode();
    shadowDirty = true;
    return explode !== explodeTarget;
  }

  /* ---- camera ---- */
  function safeInsets() {
    const sr = stage.getBoundingClientRect();
    const vr = viewsBar.getBoundingClientRect();
    const er = explodeLabel.getBoundingClientRect();
    return {
      h: sr.height || 1,
      top: vr.height ? vr.bottom - sr.top + 8 : 0,
      bottom: er.height ? sr.bottom - er.top + 8 : 0,
    };
  }

  function boxAt(e, onlyVisible = true) {
    const box = new Box3();
    for (const p of parts) {
      if (onlyVisible && !groups.get(p.group).visible) continue;
      box.union(p.restBox.clone().translate(p.offsetWorld.clone().multiplyScalar(e)));
    }
    return box.isEmpty() ? fullBox.clone() : box;
  }

  const corner = new Vector3();
  function computeView(box, dir, margin) {
    const ins = safeInsets();
    const tanV = Math.tan(MathUtils.degToRad(camera.fov / 2));
    const tanH = tanV * camera.aspect;
    const sv = Math.max(0.4, (ins.h - ins.top - ins.bottom) / ins.h);
    const back = dir.clone().normalize();
    const right = new Vector3().crossVectors(UP, back);
    if (right.lengthSq() < 1e-10) right.set(1, 0, 0);
    right.normalize();
    const up = new Vector3().crossVectors(back, right).normalize();
    const center = box.getCenter(new Vector3());
    let d = 0;
    for (let i = 0; i < 8; i++) {
      corner.set(i & 1 ? box.max.x : box.min.x, i & 2 ? box.max.y : box.min.y, i & 4 ? box.max.z : box.min.z).sub(center);
      const x = Math.abs(corner.dot(right));
      const y = Math.abs(corner.dot(up));
      const z = corner.dot(back);
      d = Math.max(d, z + Math.max(x / (tanH * margin), y / (tanV * sv * margin)));
    }
    d = MathUtils.clamp(d, controls.minDistance * 1.05, controls.maxDistance * 0.95);
    // Centre the subject in the area between the toolbar and the bottom row.
    const shift = ((ins.top - ins.bottom) / ins.h) * d * tanV;
    const target = center.addScaledVector(up, shift);
    // In the three-quarter preset, the front wing is substantially closer
    // than the tail. Offset their perspective imbalance for a complete car.
    if (margin === VIEWS.hero.margin && box.max.x - box.min.x > 5) {
      target.addScaledVector(right, -0.3).addScaledVector(up, -0.14);
    }
    return { target, position: target.clone().addScaledVector(back, d) };
  }

  const sph0 = new Spherical();
  const sph1 = new Spherical();
  const sph = new Spherical();
  function flyTo(view, ms = 900, ease = easeInOut) {
    if (reduceMotion.matches || ms <= 0) {
      tween = null;
      controls.target.copy(view.target);
      camera.position.copy(view.position);
      controls.update();
      invalidate();
      return;
    }
    sph0.setFromVector3(camera.position.clone().sub(controls.target));
    sph1.setFromVector3(view.position.clone().sub(view.target));
    let dTheta = sph1.theta - sph0.theta;
    dTheta = ((((dTheta + Math.PI) % TAU) + TAU) % TAU) - Math.PI;
    tween = {
      t0: performance.now(),
      ms,
      ease,
      fromT: controls.target.clone(),
      toT: view.target.clone(),
      r0: sph0.radius,
      r1: sph1.radius,
      p0: sph0.phi,
      p1: sph1.phi,
      th0: sph0.theta,
      dTheta,
    };
    controls.enableDamping = false; // drop any leftover inertia while flying
    invalidate();
  }
  function stepTween(now) {
    const tw = tween;
    const k = tw.ease(Math.min(1, (now - tw.t0) / tw.ms));
    controls.target.lerpVectors(tw.fromT, tw.toT, k);
    sph.set(MathUtils.lerp(tw.r0, tw.r1, k), MathUtils.lerp(tw.p0, tw.p1, k), tw.th0 + tw.dTheta * k);
    camera.position.setFromSpherical(sph).add(controls.target);
    if (k >= 1) {
      tween = null;
      controls.enableDamping = true;
      return false;
    }
    return true;
  }

  function setView(name) {
    for (const b of viewsBar.querySelectorAll('[data-view]')) b.setAttribute('aria-pressed', String(b.dataset.view === name));
  }
  function goView(name, opts = {}) {
    const v = VIEWS[name];
    if (!v) return;
    const dir = new Vector3().setFromSphericalCoords(1, v.phi, v.theta);
    flyTo(computeView(opts.box || boxAt(explodeTarget), dir, v.margin), opts.ms ?? 900, opts.ease);
    setView(name);
  }
  function frameSelection() {
    if (!selected) return;
    const box = selected.restBox.clone().translate(selected.offsetWorld.clone().multiplyScalar(explodeTarget));
    const dir = camera.position.clone().sub(controls.target);
    flyTo(computeView(box, dir, 0.62), 700);
    setView(null);
  }
  function resetAll() {
    for (const g of groups.values()) g.visible = true;
    applyVisibility();
    explodeTarget = 0;
    setExplodeUI(0);
    select(null);
    goView('hero', { box: boxAt(0, false) });
  }

  viewsBar.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    if (b.dataset.view) goView(b.dataset.view);
    else if (b.dataset.action === 'reset') resetAll();
  });
  chip.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    if (b.dataset.action === 'frame') frameSelection();
    else if (b.dataset.action === 'clear') select(null);
  });

  // Shortcuts apply only when focus is on the page itself or inside the explorer.
  document.addEventListener('keydown', (e) => {
    if (!model || root.dataset.state !== 'ready' || e.ctrlKey || e.metaKey || e.altKey) return;
    const t = e.target;
    if (t !== document.body && !root.contains(t)) return;
    if (t.matches && t.matches('input, textarea, select, [contenteditable="true"]')) return;
    const k = e.key.toLowerCase();
    if (VIEW_KEYS[k]) goView(VIEW_KEYS[k]);
    else if (k === 'r') resetAll();
    else if (k === 'f') frameSelection();
    else if (k === 'escape' && selected) select(null);
    else return;
    e.preventDefault();
  });

  /* ---- reveal ---- */
  function reveal() {
    hint.textContent = coarse.matches
      ? 'Drag to orbit · Pinch to zoom · Tap a part'
      : 'Drag to orbit · Right-drag to pan · Scroll to zoom · Click a part';
    viewsBar.hidden = false;
    bottom.hidden = false;
    setExplodeUI(0);
    const hero = VIEWS.hero;
    const dir = new Vector3().setFromSphericalCoords(1, hero.phi, hero.theta);
    const view = computeView(boxAt(0), dir, hero.margin);
    if (reduceMotion.matches) {
      flyTo(view, 0);
    } else {
      // Settle into the hero from a slightly wider, rotated start.
      const off = view.position.clone().sub(view.target);
      const s = new Spherical().setFromVector3(off);
      s.theta -= 0.45;
      s.radius *= 1.18;
      s.phi = Math.max(0.5, s.phi - 0.06);
      controls.target.copy(view.target);
      camera.position.setFromSpherical(s).add(view.target);
      controls.update();
      flyTo(view, 1600, easeOut);
    }
    setView('hero');
    invalidate();
  }

  loadModel();
}

function boot() {
  const root = document.getElementById('explorer');
  if (root) init(root);
}
if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot, { once: true });
else boot();
