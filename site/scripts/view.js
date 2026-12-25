let library;

const load = () => (library ??= import("../vendor/three.min.js"));

function lightRoom(three, renderer) {
  const room = new three.Scene();
  const wall = new three.MeshBasicMaterial({ color: 0x4d535c, side: three.BackSide });
  room.add(new three.Mesh(new three.BoxGeometry(20, 20, 20), wall));
  const panels = [
    [[-6, 7, 5], [7, 5], 13],
    [[8, 3, 4], [3, 8], 5],
    [[0, 9, -4], [9, 3], 3],
    [[-8, 1, -5], [3, 9], 5],
    [[0, -8, 0], [14, 14], 0.25],
  ];
  panels.forEach(([position, size, power]) => {
    const material = new three.MeshBasicMaterial({ side: 2 });
    material.color.setScalar(power);
    const panel = new three.Mesh(new three.PlaneGeometry(...size), material);
    panel.position.set(...position);
    panel.lookAt(0, 0, 0);
    room.add(panel);
  });
  const generator = new three.PMREMGenerator(renderer);
  const { texture } = generator.fromScene(room, 0.03);
  generator.dispose();
  return texture;
}

function contactShadow(three) {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 256;
  const paint = canvas.getContext("2d");
  const fade = paint.createRadialGradient(128, 128, 0, 128, 128, 128);
  for (let stop = 0; stop <= 1; stop += 0.05) {
    const strength = 56 / (1 + Math.exp((stop - 0.68) * 15)) * Math.min(1, (1 - stop) * 5);
    fade.addColorStop(stop, `rgb(24 30 42 / ${strength.toFixed(2)}%)`);
  }
  paint.fillStyle = fade;
  paint.fillRect(0, 0, 256, 256);
  const map = new three.CanvasTexture(canvas);
  const material = new three.MeshBasicMaterial({ map, transparent: true, depthWrite: false, toneMapped: false });
  const shadow = new three.Mesh(new three.PlaneGeometry(1, 1), material);
  shadow.rotation.x = -Math.PI / 2;
  shadow.renderOrder = -1;
  return shadow;
}

function draftsman(three, resolution) {
  const paper = new three.MeshBasicMaterial({
    color: 0x1f2de6, toneMapped: false, polygonOffset: true, polygonOffsetFactor: 1.5, polygonOffsetUnits: 2,
  });
  const mesh = new three.MeshBasicMaterial({
    color: 0xffffff, toneMapped: false, wireframe: true, transparent: true, opacity: 0.09, depthWrite: false,
  });
  const line = new three.LineBasicMaterial({ color: 0xffffff, toneMapped: false });
  const outline = new three.ShaderMaterial({
    side: three.BackSide,
    uniforms: { resolution: { value: resolution }, width: { value: 1.5 } },
    vertexShader: `uniform vec2 resolution; uniform float width;
      void main() {
        vec4 place = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
        vec2 out2 = normalize((normalMatrix * normal).xy + 1e-5);
        place.xy += out2 * width * 2.0 / resolution * place.w;
        gl_Position = place;
      }`,
    fragmentShader: "void main() { gl_FragColor = vec4(1.0); }",
  });
  return (object) => {
    const drawing = object.clone();
    const parts = [];
    drawing.traverse((part) => { if (part.isMesh) parts.push(part); });
    parts.forEach((part) => {
      part.material = paper;
      part.add(
        new three.LineSegments(new three.EdgesGeometry(part.geometry, 32), line),
        new three.Mesh(part.geometry, outline),
        new three.Mesh(part.geometry, mesh),
      );
    });
    return drawing;
  };
}

export async function createView(stage, turn, seam) {
  const three = await load();
  const renderer = new three.WebGLRenderer({
    antialias: true, alpha: true, failIfMajorPerformanceCaveat: true, powerPreference: "low-power",
  });
  renderer.toneMapping = three.ACESFilmicToneMapping;
  renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
  renderer.setScissorTest(true);

  const canvas = renderer.domElement;
  canvas.tabIndex = 0;
  canvas.setAttribute("role", "img");
  stage.prepend(canvas);

  const views = JSON.parse(stage.dataset.views);
  const resolution = new three.Vector2(1, 1);
  const draft = draftsman(three, resolution);
  const heat = new three.MeshStandardMaterial({ vertexColors: true, roughness: 0.9, metalness: 0, toneMapped: false, envMapIntensity: 0.3 });
  const room = lightRoom(three, renderer);
  const camera = new three.PerspectiveCamera(20, 1, 0.01, 1000);
  const centre = new three.Vector3();
  const lens = { fov: 20, reach: 1, height: 0, heading: 0 };

  const makeSide = (shaded) => {
    const scene = new three.Scene();
    const table = new three.Group();
    scene.add(table);
    if (shaded) {
      scene.environment = room;
      const key = new three.DirectionalLight(0xffffff, 0.9);
      key.position.set(-3, 5, 4);
      scene.add(key);
    }
    return { scene, table };
  };
  const near = makeSide(true);
  const past = makeSide(true);
  const shadow = contactShadow(three);

  const loader = new three.GLTFLoader().setMeshoptDecoder(three.MeshoptDecoder);
  const models = new Map();
  const drawings = new Map();
  const fetchModel = (url) => {
    if (!models.has(url)) models.set(url, loader.loadAsync(url).then((file) => file.scene));
    return models.get(url);
  };
  let frame = 0;
  let last = 0;
  let wanted;

  const paint = (now) => {
    frame = 0;
    const elapsed = Math.min(50, now - last);
    last = now;
    if (!stage.classList.contains("is-dragging") && Math.abs(turn.spin) > 0.00004) {
      turn.yaw += turn.spin * elapsed;
      turn.spin *= Math.exp(-elapsed / 260);
      draw();
    }
    const tilt = Math.max(-0.35, Math.min(1.45, lens.height + turn.pitch));
    const distance = lens.reach / turn.zoom;
    camera.position.set(
      centre.x + distance * Math.cos(tilt) * Math.sin(lens.heading),
      centre.y + distance * Math.sin(tilt),
      centre.z + distance * Math.cos(tilt) * Math.cos(lens.heading),
    );
    camera.lookAt(centre);
    near.table.rotation.y = past.table.rotation.y = turn.yaw;
    shadow.visible = tilt > 0;
    const { clientWidth, clientHeight } = stage;
    const cut = Math.max(0, Math.min(clientWidth, Math.round(seam())));
    [[near, 0, cut], [past, cut, clientWidth - cut]].forEach(([side, from, width]) => {
      if (width <= 0) return;
      renderer.setScissor(from, 0, width, clientHeight);
      renderer.render(side.scene, camera);
    });
  };

  function draw() {
    if (!frame) frame = requestAnimationFrame(paint);
  }

  const fit = () => {
    const { clientWidth, clientHeight } = stage;
    if (!clientWidth || !clientHeight) return;
    renderer.setSize(clientWidth, clientHeight, false);
    resolution.set(clientWidth, clientHeight);
    camera.aspect = clientWidth / clientHeight;
    camera.fov = lens.fov;
    camera.updateProjectionMatrix();
    draw();
  };
  new ResizeObserver(fit).observe(stage);

  const aim = ({ position, target, fov, exposure, name }) => {
    centre.set(...target);
    const offset = new three.Vector3(...position).sub(centre);
    lens.fov = fov;
    lens.reach = offset.length();
    lens.height = Math.asin(offset.y / lens.reach);
    lens.heading = Math.atan2(offset.x, offset.z);
    camera.near = lens.reach / 50;
    camera.far = lens.reach * 20;
    renderer.toneMappingExposure = exposure;
    canvas.setAttribute("aria-label", `${name} in 3D. Use the arrow keys to rotate it.`);
  };

  async function show(shot) {
    const { model, change, view } = shot.dataset;
    wanted = shot;
    const [object, painted] = await Promise.all([fetchModel(model), change && fetchModel(change)]);
    if (wanted !== shot) return;
    if (painted) painted.traverse((part) => { if (part.isMesh) part.material = heat; });
    else if (!drawings.has(model)) drawings.set(model, draft(object));
    near.table.clear();
    near.table.add(object, shadow);
    past.table.clear();
    past.table.add(painted || drawings.get(model));
    near.table.rotation.y = 0;
    const box = new three.Box3().setFromObject(object);
    const size = box.getSize(new three.Vector3());
    shadow.position.set((box.min.x + box.max.x) / 2, box.min.y, (box.min.z + box.max.z) / 2);
    shadow.scale.set(size.x * 1.34, size.z * 1.34, 1);
    aim(views[view]);
    fit();
  }

  return { canvas, draw, show };
}
