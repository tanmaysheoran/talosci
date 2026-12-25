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

export async function createView(stage, turn) {
  const three = await load();
  const renderer = new three.WebGLRenderer({
    antialias: true, alpha: true, failIfMajorPerformanceCaveat: true, powerPreference: "low-power",
  });
  renderer.toneMapping = three.ACESFilmicToneMapping;
  renderer.setPixelRatio(Math.min(devicePixelRatio, 2));

  const canvas = renderer.domElement;
  canvas.tabIndex = 0;
  canvas.setAttribute("role", "img");
  canvas.setAttribute("aria-label", `${stage.dataset.scene} in 3D. Use the arrow keys to rotate it.`);
  stage.prepend(canvas);

  const { position, target, fov, aspect, exposure } = JSON.parse(stage.dataset.view);
  renderer.toneMappingExposure = exposure;
  const centre = new three.Vector3(...target);
  const offset = new three.Vector3(...position).sub(centre);
  const reach = offset.length();
  const height = Math.asin(offset.y / reach);
  const heading = Math.atan2(offset.x, offset.z);

  const scene = new three.Scene();
  scene.environment = lightRoom(three, renderer);
  const key = new three.DirectionalLight(0xffffff, 0.9);
  key.position.set(-3, 5, 4);
  scene.add(key);
  const table = new three.Group();
  const shadow = contactShadow(three);
  scene.add(table);
  const camera = new three.PerspectiveCamera(fov, aspect, reach / 50, reach * 20);

  const loader = new three.GLTFLoader().setMeshoptDecoder(three.MeshoptDecoder);
  const models = new Map();
  const heat = new three.MeshStandardMaterial({ vertexColors: true, roughness: 0.9, metalness: 0, toneMapped: false, envMapIntensity: 0.3 });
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
    const tilt = Math.max(-0.35, Math.min(1.45, height + turn.pitch));
    const distance = reach / turn.zoom;
    camera.position.set(
      centre.x + distance * Math.cos(tilt) * Math.sin(heading),
      centre.y + distance * Math.sin(tilt),
      centre.z + distance * Math.cos(tilt) * Math.cos(heading),
    );
    camera.lookAt(centre);
    table.rotation.y = turn.yaw;
    shadow.visible = tilt > 0;
    renderer.render(scene, camera);
  };

  function draw() {
    if (!frame) frame = requestAnimationFrame(paint);
  }

  const fit = () => {
    const { clientWidth, clientHeight } = stage;
    if (!clientWidth || !clientHeight) return;
    renderer.setSize(clientWidth, clientHeight, false);
    camera.aspect = clientWidth / clientHeight;
    camera.updateProjectionMatrix();
    draw();
  };
  new ResizeObserver(fit).observe(stage);

  async function show(image) {
    const { model } = image.dataset;
    const showsChange = "heat" in image.dataset;
    wanted = image;
    if (!models.has(model)) models.set(model, loader.loadAsync(model).then((file) => file.scene));
    const object = await models.get(model);
    if (wanted !== image) return;
    object.traverse((part) => {
      if (!part.isMesh) return;
      part.userData.finish ??= part.material;
      part.userData.finish.vertexColors = false;
      part.material = showsChange ? heat : part.userData.finish;
    });
    table.clear();
    table.add(object, shadow);
    table.rotation.y = 0;
    const box = new three.Box3().setFromObject(object);
    const size = box.getSize(new three.Vector3());
    shadow.position.set((box.min.x + box.max.x) / 2, box.min.y, (box.min.z + box.max.z) / 2);
    shadow.scale.set(size.x * 1.34, size.z * 1.34, 1);
    draw();
  }

  return { canvas, draw, show };
}
