export type Vec3 = [number, number, number];
export type QuadKind = 'main' | 'flap' | 'endplate' | 'pylon';

export const HALF_SPAN = 1.78;
export const CAMERA_DISTANCE = 5.1;
export const SPAN_SEGS = 26;
export const CHORD_SEGS = 10;

export const modelBounds: Vec3[] = [
	[-1.04, -0.46, -HALF_SPAN], [0.83, -0.46, -HALF_SPAN],
	[-1.04, 0.66, -HALF_SPAN], [0.83, 0.66, -HALF_SPAN],
	[-1.04, -0.46, HALF_SPAN], [0.83, -0.46, HALF_SPAN],
	[-1.04, 0.66, HALF_SPAN], [0.83, 0.66, HALF_SPAN],
	[-0.46, -0.94, -0.09], [-0.28, -0.94, 0.09],
];

export interface Quad {
	pts: [Vec3, Vec3, Vec3, Vec3];
	heat: number;
	kind: QuadKind;
}

export function airfoilY(u: number, camber: number, thick: number) {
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

export function buildWingQuads(drs: number): Quad[] {
	const quads: Quad[] = [];

	function addElement(x0: number, y0: number, chord: number, aoaDeg: number, isFlap: boolean) {
		const rad = (aoaDeg * Math.PI) / 180;
		const cosA = Math.cos(rad);
		const sinA = Math.sin(rad);
		const camber = isFlap ? 0.11 : 0.085;
		const thick = isFlap ? 0.15 : 0.13;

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

