type Vec3 = [number, number, number];
type QuadKind = 'main' | 'flap' | 'endplate' | 'pylon';

const HALF_SPAN = 1.78;
const CAMERA_DISTANCE = 5.1;
const SPAN_SEGS = 26;
const CHORD_SEGS = 10;

const modelBounds: Vec3[] = [
	[-1.04, -0.46, -HALF_SPAN], [0.83, -0.46, -HALF_SPAN],
	[-1.04, 0.66, -HALF_SPAN], [0.83, 0.66, -HALF_SPAN],
	[-1.04, -0.46, HALF_SPAN], [0.83, -0.46, HALF_SPAN],
	[-1.04, 0.66, HALF_SPAN], [0.83, 0.66, HALF_SPAN],
	[-0.46, -0.94, -0.09], [-0.28, -0.94, 0.09],
];

interface Quad {
	pts: [Vec3, Vec3, Vec3, Vec3];
	heat: number;
	kind: QuadKind;
}

interface Palette {
	gridMinor: string;
	gridMajor: string;
	bounds: string;
	main: [number, number, number];
	flap: [number, number, number];
	endplate: [number, number, number];
	pylon: [number, number, number];
	edge: string;
	wireWingFill: string;
	wireWingStroke: string;
	wirePlateFill: string;
	wirePlateStroke: string;
	wirePylonStroke: string;
}

const presets = {
	iso: { yaw: 0.96, pitch: 0.39 },
	front: { yaw: Math.PI / 2, pitch: 0 },
	side: { yaw: 0, pitch: 0 },
	top: { yaw: Math.PI / 2, pitch: Math.PI / 2 },
} as const;

type PresetName = keyof typeof presets;
type RenderMode = 'heatmap' | 'wire' | 'solid';

function airfoilY(u: number, camber: number, thick: number) {
	const yt =
		thick *
		(2.969 * Math.sqrt(Math.max(u, 0)) -
			1.26 * u -
			3.516 * u * u +
			2.843 * u * u * u -
			1.015 * Math.pow(u, 4));
	const yc = camber * 4 * u * (1 - u);
	return -(yc + yt * 0.5);
}

function buildWingQuads(drs: number): Quad[] {
	const quads: Quad[] = [];

	function addElement(x0: number, y0: number, chord: number, aoaDeg: number, isFlap: boolean) {
		const rad = (aoaDeg * Math.PI) / 180;
		const cosA = Math.cos(rad);
		const sinA = Math.sin(rad);
		const camber = isFlap ? 0.11 : 0.085;
		const thick = isFlap ? 0.15 : 0.13;

		// The flap pivots about its trailing edge. Opening DRS lifts its leading edge
		// away from the mainplane while keeping the hinge fixed on the endplates.
		if (isFlap) {
			x0 -= chord * cosA;
			y0 -= chord * sinA;
		}

		for (let i = 0; i < SPAN_SEGS; i++) {
			const z0 = -HALF_SPAN + (i / SPAN_SEGS) * HALF_SPAN * 2;
			const z1 = -HALF_SPAN + ((i + 1) / SPAN_SEGS) * HALF_SPAN * 2;
			const spanPos = (z0 + z1) / 2 / HALF_SPAN;
			const spanWave = 0.5 + 0.5 * Math.sin(spanPos * 2.6 + (isFlap ? 0.6 : 0));

			for (let j = 0; j < CHORD_SEGS; j++) {
				const u0 = j / CHORD_SEGS;
				const u1 = (j + 1) / CHORD_SEGS;
				const lx0 = u0 * chord;
				const lx1 = u1 * chord;
				const ly0 = airfoilY(u0, camber, thick);
				const ly1 = airfoilY(u1, camber, thick);

				const px0 = x0 + lx0 * cosA - ly0 * sinA;
				const py0 = y0 + lx0 * sinA + ly0 * cosA;
				const px1 = x0 + lx1 * cosA - ly1 * sinA;
				const py1 = y0 + lx1 * sinA + ly1 * cosA;

				const uMid = (u0 + u1) / 2;
				// A synthetic field illustrates the change in loading.
				let heat: number;
				if (isFlap) {
					const closed = 0.48 + uMid * 0.5 + spanWave * 0.06;
					const open = 0.16 + uMid * 0.32 + spanWave * 0.05;
					heat = closed * (1 - drs) + open * drs;
				} else {
					heat = 0.04 + uMid * 0.24 + spanWave * 0.06;
				}

				quads.push({
					pts: [
						[px0, py0, z0],
						[px1, py1, z0],
						[px1, py1, z1],
						[px0, py0, z1],
					],
					heat: Math.max(0, Math.min(1, heat)),
					kind: isFlap ? 'flap' : 'main',
				});
			}
		}
	}

	addElement(-0.96, -0.1, 1.2, 8, false);
	addElement(0.67, 0.45, 0.64, 27 - 23 * drs, true);

	// Interpolate the mesh between the lower chamfers and the sloped upper edge.
	const plateStations = [
		{ x: -1.04, bottom: -0.2, top: 0.29 },
		{ x: -0.78, bottom: -0.46, top: 0.39 },
		{ x: -0.48, bottom: -0.46, top: 0.44 },
		{ x: -0.15, bottom: -0.46, top: 0.5 },
		{ x: 0.18, bottom: -0.46, top: 0.55 },
		{ x: 0.52, bottom: -0.46, top: 0.61 },
		{ x: 0.83, bottom: -0.25, top: 0.66 },
	];
	const plateRows = 4;

	for (const side of [-1, 1]) {
		const z = side * HALF_SPAN;
		for (let i = 0; i < plateStations.length - 1; i++) {
			const a = plateStations[i];
			const b = plateStations[i + 1];
			for (let j = 0; j < plateRows; j++) {
				const lower = j / plateRows;
				const upper = (j + 1) / plateRows;
				quads.push({
					pts: [
						[a.x, a.bottom + (a.top - a.bottom) * lower, z],
						[b.x, b.bottom + (b.top - b.bottom) * lower, z],
						[b.x, b.bottom + (b.top - b.bottom) * upper, z],
						[a.x, a.bottom + (a.top - a.bottom) * upper, z],
					],
					heat: 0,
					kind: 'endplate',
				});
			}
		}
	}

	// Taper the central support from the mainplane down to the mounting face.
	const mountTop: Vec3[] = [
		[-0.62, -0.14, -0.09], [-0.22, -0.14, -0.09],
		[-0.22, -0.14, 0.09], [-0.62, -0.14, 0.09],
	];
	const mountBase: Vec3[] = [
		[-0.46, -0.94, -0.09], [-0.28, -0.94, -0.09],
		[-0.28, -0.94, 0.09], [-0.46, -0.94, 0.09],
	];
	for (let i = 0; i < mountTop.length; i++) {
		const next = (i + 1) % mountTop.length;
		quads.push({
			pts: [mountTop[i], mountTop[next], mountBase[next], mountBase[i]],
			heat: 0,
			kind: 'pylon',
		});
	}

	return quads;
}

function getPalette(): Palette {
	const light = document.documentElement.dataset.theme === 'light';
	if (light) {
		return {
			gridMinor: 'rgba(22, 91, 207, 0.085)',
			gridMajor: 'rgba(22, 91, 207, 0.17)',
			bounds: 'rgba(22, 91, 207, 0.2)',
			main: [178, 195, 220],
			flap: [206, 219, 236],
			endplate: [134, 153, 184],
			pylon: [114, 132, 164],
			edge: 'rgba(20, 34, 58, 0.3)',
			wireWingFill: 'rgba(22, 91, 207, 0.05)',
			wireWingStroke: 'rgba(22, 91, 207, 0.62)',
			wirePlateFill: 'rgba(80, 105, 145, 0.04)',
			wirePlateStroke: 'rgba(80, 105, 145, 0.36)',
			wirePylonStroke: 'rgba(80, 105, 145, 0.32)',
		};
	}
	return {
		gridMinor: 'rgba(160, 190, 235, 0.07)',
		gridMajor: 'rgba(160, 190, 235, 0.16)',
		bounds: 'rgba(120, 165, 255, 0.22)',
		main: [86, 108, 146],
		flap: [112, 136, 174],
		endplate: [52, 68, 96],
		pylon: [42, 56, 80],
		edge: 'rgba(7, 10, 16, 0.34)',
		wireWingFill: 'rgba(96, 150, 255, 0.06)',
		wireWingStroke: 'rgba(146, 186, 255, 0.58)',
		wirePlateFill: 'rgba(120, 145, 180, 0.025)',
		wirePlateStroke: 'rgba(150, 175, 210, 0.3)',
		wirePylonStroke: 'rgba(140, 164, 200, 0.28)',
	};
}

const heatStops = [
	[37, 99, 235],
	[6, 182, 212],
	[34, 197, 94],
	[245, 158, 11],
	[239, 68, 68],
];

function heatColor(t: number, shade: number) {
	const s = Math.max(0, Math.min(1, t)) * (heatStops.length - 1);
	const i = Math.min(heatStops.length - 2, Math.floor(s));
	const f = s - i;
	const c0 = heatStops[i];
	const c1 = heatStops[i + 1];
	const r = Math.round((c0[0] + (c1[0] - c0[0]) * f) * shade);
	const g = Math.round((c0[1] + (c1[1] - c0[1]) * f) * shade);
	const b = Math.round((c0[2] + (c1[2] - c0[2]) * f) * shade);
	return `rgb(${r},${g},${b})`;
}

function shadeRgb(rgb: [number, number, number], shade: number) {
	const r = Math.min(255, Math.round(rgb[0] * shade));
	const g = Math.min(255, Math.round(rgb[1] * shade));
	const b = Math.min(255, Math.round(rgb[2] * shade));
	return `rgb(${r},${g},${b})`;
}

function wrapAngle(angle: number) {
	const turn = 2 * Math.PI;
	return ((angle + Math.PI) % turn + turn) % turn - Math.PI;
}

function clampPitch(pitch: number) {
	return Math.max(-0.35, Math.min(Math.PI / 2, pitch));
}

function initWing(root: HTMLElement) {
	const rawCanvas = root.querySelector<HTMLCanvasElement>('[data-wing-canvas]');
	const coords = root.querySelector<HTMLElement>('[data-wing-coords]');
	const status = root.querySelector<HTMLElement>('[data-wing-status]');
	if (!rawCanvas) return;
	const canvas: HTMLCanvasElement = rawCanvas;
	const rawCtx = canvas.getContext('2d');
	if (!rawCtx) return;
	const ctx: CanvasRenderingContext2D = rawCtx;

	const modeButtons = [...root.querySelectorAll<HTMLButtonElement>('[data-wing-mode]')];
	const camButtons = [...root.querySelectorAll<HTMLButtonElement>('[data-wing-cam]')];
	const drsButton = root.querySelector<HTMLButtonElement>('[data-wing-drs]');
	const spinButton = root.querySelector<HTMLButtonElement>('[data-wing-spin]');
	const resetButton = root.querySelector<HTMLButtonElement>('[data-wing-reset]');

	const motionPreference = window.matchMedia('(prefers-reduced-motion: reduce)');
	const state = {
		yaw: presets.iso.yaw as number,
		pitch: presets.iso.pitch as number,
		targetYaw: presets.iso.yaw as number,
		targetPitch: presets.iso.pitch as number,
		mode: 'heatmap' as RenderMode,
		drs: false,
		drsPosition: 0,
		spin: false,
		visible: true,
		pointer: null as number | null,
		lastX: 0,
		lastY: 0,
	};
	let quads = buildWingQuads(0);
	let palette = getPalette();
	let lastFrame: number | undefined;
	let cy = 0;
	let sy = 0;
	let cp = 0;
	let sp = 0;
	let focalLength = 0;
	let centerX = 0;
	let centerY = 0;

	let W = 600;
	let H = 400;
	let rafId = 0;

	function resize() {
		const rect = canvas.getBoundingClientRect();
		if (!rect.width || !rect.height) return;
		const dpr = Math.min(window.devicePixelRatio || 1, 2);
		W = rect.width;
		H = rect.height;
		canvas.width = Math.round(W * dpr);
		canvas.height = Math.round(H * dpr);
		ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
	}

	function project(p: Vec3) {
		const x1 = p[0] * cy - p[2] * sy;
		const z1 = p[0] * sy + p[2] * cy;
		const y2 = p[1] * cp + z1 * sp;
		const z2 = z1 * cp - p[1] * sp;

		const scale = focalLength / (CAMERA_DISTANCE + z2);
		return {
			x: centerX + x1 * scale,
			y: centerY - y2 * scale,
			z: z2,
		};
	}

	function drawLine3D(a: Vec3, b: Vec3, stroke: string, width = 1, dash?: number[]) {
		const pa = project(a);
		const pb = project(b);
		ctx.save();
		ctx.strokeStyle = stroke;
		ctx.lineWidth = width;
		if (dash) ctx.setLineDash(dash);
		ctx.beginPath();
		ctx.moveTo(pa.x, pa.y);
		ctx.lineTo(pb.x, pb.y);
		ctx.stroke();
		ctx.restore();
	}

	function render() {
		ctx.clearRect(0, 0, W, H);
		const pal = palette;
		cy = Math.cos(state.yaw);
		sy = Math.sin(state.yaw);
		cp = Math.cos(state.pitch);
		sp = Math.sin(state.pitch);
		// Fit the model inside the stage while reserving room for the corner labels.
		centerX = 0;
		centerY = 0;
		focalLength = 1;
		const bounds = modelBounds.map(project);
		const left = Math.min(...bounds.map(({ x }) => x));
		const right = Math.max(...bounds.map(({ x }) => x));
		const top = Math.min(...bounds.map(({ y }) => y));
		const bottom = Math.max(...bounds.map(({ y }) => y));
		focalLength = Math.min(
			W * 1.02,
			H * 1.8,
			W * 0.9 / (right - left),
			H * 0.74 / (bottom - top),
		);
		centerX = W / 2 - (left + right) * focalLength / 2;
		centerY = H / 2 - (top + bottom) * focalLength / 2;

		const floorY = -1.06;
		for (let g = -2.5; g <= 2.51; g += 0.5) {
			const major = Math.abs(g) < 0.01;
			const stroke = major ? pal.gridMajor : pal.gridMinor;
			drawLine3D([g, floorY, -2.5], [g, floorY, 2.5], stroke, 1);
			drawLine3D([-2.5, floorY, g], [2.5, floorY, g], stroke, 1);
		}

		const bx0 = -1.16;
		const bx1 = 0.94;
		const by0 = -1.06;
		const by1 = 0.82;
		const bz0 = -2.02;
		const bz1 = 2.02;
		const corners: Vec3[] = [
			[bx0, by0, bz0],
			[bx1, by0, bz0],
			[bx1, by0, bz1],
			[bx0, by0, bz1],
			[bx0, by1, bz0],
			[bx1, by1, bz0],
			[bx1, by1, bz1],
			[bx0, by1, bz1],
		];
		const edges = [
			[0, 1],
			[1, 2],
			[2, 3],
			[3, 0],
			[4, 5],
			[5, 6],
			[6, 7],
			[7, 4],
			[0, 4],
			[1, 5],
			[2, 6],
			[3, 7],
		] as const;
		for (const [a, b] of edges) {
			drawLine3D(corners[a], corners[b], pal.bounds, 1, [4, 4]);
		}

		// Endplates bound every other surface in Z. Sorting solely by face centers
		// lets the finer mesh bleed through the larger endplate cells at an angle.
		const cameraZ = -CAMERA_DISTANCE * cy * cp;
		const projected = quads.map((q) => {
			const ps = q.pts.map(project);
			const avgZ = (ps[0].z + ps[1].z + ps[2].z + ps[3].z) * 0.25;
			let layer = 0;
			if (q.kind === 'endplate') {
				const side = Math.sign(q.pts[0][2]);
				layer = cameraZ * side > HALF_SPAN ? 1 : -1;
			}
			return { q, ps, z: avgZ, layer };
		});
		projected.sort((a, b) => a.layer - b.layer || b.z - a.z);

		ctx.lineJoin = 'round';

		for (const item of projected) {
			const { q, ps } = item;
			const isWing = q.kind === 'main' || q.kind === 'flap';
			const depthShade = Math.max(0.7, Math.min(1.08, 0.96 - item.z * 0.075));

			ctx.beginPath();
			ctx.moveTo(ps[0].x, ps[0].y);
			ctx.lineTo(ps[1].x, ps[1].y);
			ctx.lineTo(ps[2].x, ps[2].y);
			ctx.lineTo(ps[3].x, ps[3].y);
			ctx.closePath();

			if (state.mode === 'wire') {
				ctx.fillStyle = isWing ? pal.wireWingFill : pal.wirePlateFill;
				ctx.fill();
				if (isWing) {
					ctx.strokeStyle = q.heat > 0.08 ? heatColor(q.heat, 1) : pal.wireWingStroke;
					ctx.lineWidth = 0.85;
				} else if (q.kind === 'pylon') {
					ctx.strokeStyle = pal.wirePylonStroke;
					ctx.lineWidth = 0.55;
				} else {
					ctx.strokeStyle = pal.wirePlateStroke;
					ctx.lineWidth = 0.55;
				}
				ctx.stroke();
			} else {
				ctx.fillStyle = state.mode === 'heatmap' && isWing
					? heatColor(q.heat, depthShade)
					: shadeRgb(pal[q.kind], depthShade * (q.kind === 'flap' ? 1.06 : 1));
				ctx.fill();
				ctx.strokeStyle = pal.edge;
				ctx.lineWidth = 0.55;
				ctx.stroke();
			}
		}
	}

	function updateHud() {
		if (!coords) return;
		const yawDeg = Math.round((wrapAngle(state.yaw) * 180) / Math.PI);
		const pitchDeg = Math.round((state.pitch * 180) / Math.PI);
		const sign = (n: number) => (n > 0 ? `+${n}` : `${n}`);
		const label = `YAW ${sign(yawDeg)}° · PITCH ${sign(pitchDeg)}°`;
		if (coords.textContent !== label) coords.textContent = label;
	}

	function setCameraActive(active?: PresetName) {
		for (const button of camButtons) {
			const on = button.dataset.wingCam === active;
			button.setAttribute('aria-pressed', String(on));
		}
	}

	function setSpin(on: boolean) {
		if (on) setCameraActive();
		state.spin = on;
		spinButton?.setAttribute('aria-pressed', String(on));
		if (on) schedule();
	}

	function setMode(mode: RenderMode) {
		state.mode = mode;
		for (const button of modeButtons) {
			button.setAttribute('aria-pressed', String(button.dataset.wingMode === mode));
		}
		schedule();
	}

	function setCamera(name: PresetName, immediate = false) {
		setSpin(false);
		setCameraActive(name);
		state.targetYaw = presets[name].yaw;
		state.targetPitch = presets[name].pitch;
		if (immediate) {
			state.yaw = state.targetYaw;
			state.pitch = state.targetPitch;
		}
		schedule();
	}

	function setDrs(open: boolean, immediate = false) {
		state.drs = open;
		if (immediate) {
			state.drsPosition = Number(open);
			quads = buildWingQuads(state.drsPosition);
		}
		drsButton?.setAttribute('aria-pressed', String(open));
		if (status) {
			status.textContent = open ? 'DRS open' : 'DRS closed';
			status.classList.toggle('is-open', open);
		}
		schedule();
	}

	function tick(now: number) {
		rafId = 0;
		if (!state.visible || document.hidden) {
			lastFrame = undefined;
			return;
		}

		const dt = lastFrame === undefined ? 1 / 60 : Math.min((now - lastFrame) / 1000, 0.05);
		lastFrame = now;

		if (state.spin) {
			state.targetYaw += dt * 0.27;
		}
		const dy = wrapAngle(state.targetYaw - state.yaw);
		const dp = state.targetPitch - state.pitch;
		const easing = motionPreference.matches ? 1 : 1 - Math.exp(-9 * dt);

		// Use the shortest path to presets even after several complete turns.
		state.yaw = wrapAngle(state.yaw + dy * (Math.abs(dy) < 0.001 ? 1 : easing));
		state.pitch += dp * (Math.abs(dp) < 0.001 ? 1 : easing);
		const drsTarget = Number(state.drs);
		if (state.drsPosition !== drsTarget) {
			state.drsPosition += (drsTarget - state.drsPosition) * easing;
			if (Math.abs(drsTarget - state.drsPosition) < 0.003) state.drsPosition = drsTarget;
			quads = buildWingQuads(state.drsPosition);
		}

		render();
		updateHud();

		const orbiting = easing < 1 && (Math.abs(dy) >= 0.001 || Math.abs(dp) >= 0.001);
		if (state.spin || orbiting || state.drsPosition !== drsTarget) {
			schedule();
		} else {
			lastFrame = undefined;
		}
	}

	function schedule() {
		if (!rafId && state.visible && !document.hidden) rafId = requestAnimationFrame(tick);
	}

	canvas.addEventListener('pointerdown', (event) => {
		if (event.button !== 0 || state.pointer !== null) return;
		state.pointer = event.pointerId;
		state.lastX = event.clientX;
		state.lastY = event.clientY;
		canvas.setPointerCapture(event.pointerId);
	});

	canvas.addEventListener('pointermove', (event) => {
		if (state.pointer !== event.pointerId) return;
		const dx = event.clientX - state.lastX;
		const dy = event.clientY - state.lastY;
		if (dx === 0 && dy === 0) return;
		state.lastX = event.clientX;
		state.lastY = event.clientY;
		if (state.spin) setSpin(false);
		setCameraActive();
		state.targetYaw += dx * 0.0085;
		state.targetPitch = clampPitch(state.targetPitch + dy * 0.0075);
		schedule();
	});

	function endDrag(event: PointerEvent) {
		if (state.pointer === event.pointerId) state.pointer = null;
	}

	canvas.addEventListener('pointerup', endDrag);
	canvas.addEventListener('pointercancel', endDrag);
	canvas.addEventListener('lostpointercapture', endDrag);

	canvas.addEventListener('keydown', (event) => {
		const step = event.shiftKey ? 0.22 : 0.1;
		switch (event.key) {
			case 'ArrowLeft':
				state.targetYaw -= step;
				break;
			case 'ArrowRight':
				state.targetYaw += step;
				break;
			case 'ArrowUp':
				state.targetPitch = clampPitch(state.targetPitch + step);
				break;
			case 'ArrowDown':
				state.targetPitch = clampPitch(state.targetPitch - step);
				break;
			case 'Home':
				event.preventDefault();
				setCamera('iso', true);
				return;
			default:
				return;
		}
		event.preventDefault();
		setSpin(false);
		setCameraActive();
		state.yaw = state.targetYaw;
		state.pitch = state.targetPitch;
		schedule();
	});

	for (const button of modeButtons) {
		button.addEventListener('click', () => {
			const mode = button.dataset.wingMode;
			if (mode === 'heatmap' || mode === 'wire' || mode === 'solid') setMode(mode);
		});
	}

	for (const button of camButtons) {
		button.addEventListener('click', (event) => {
			const name = button.dataset.wingCam as PresetName;
			setCamera(name, event.detail === 0);
		});
	}

	drsButton?.addEventListener('click', (event) => setDrs(!state.drs, event.detail === 0));
	spinButton?.addEventListener('click', () => setSpin(!state.spin));
	resetButton?.addEventListener('click', (event) => {
		setMode('heatmap');
		setDrs(false, event.detail === 0);
		setCamera('iso', event.detail === 0);
	});

	const io = new IntersectionObserver(
		(entries) => {
			state.visible = Boolean(entries[0]?.isIntersecting);
			if (state.visible) schedule();
		},
		{ threshold: 0.05 },
	);
	io.observe(canvas);

	const onVisibility = () => {
		if (!document.hidden && state.visible) schedule();
	};
	document.addEventListener('visibilitychange', onVisibility);

	const resizeObserver = new ResizeObserver(() => {
		resize();
		render();
	});
	resizeObserver.observe(canvas);

	const themeObserver = new MutationObserver(() => {
		palette = getPalette();
		schedule();
	});
	themeObserver.observe(document.documentElement, {
		attributes: true,
		attributeFilter: ['data-theme'],
	});

	function onMotionPreferenceChange() {
		if (motionPreference.matches) setSpin(false);
		schedule();
	}
	motionPreference.addEventListener('change', onMotionPreferenceChange);

	window.addEventListener('pagehide', (event) => {
		if (event.persisted) return;
		cancelAnimationFrame(rafId);
		io.disconnect();
		resizeObserver.disconnect();
		themeObserver.disconnect();
		document.removeEventListener('visibilitychange', onVisibility);
		motionPreference.removeEventListener('change', onMotionPreferenceChange);
	});

	resize();
	render();
	updateHud();
}

document.querySelectorAll<HTMLElement>('[data-wing]').forEach(initWing);
