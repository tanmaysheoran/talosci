type Point = { x: number; y: number };

const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)');
let cancelRemesh: (() => void) | undefined;

/** Change the live page once, revealing it through a moving band of refined cells. */
export function changeTheme(applyTheme: () => void, button?: HTMLButtonElement) {
	cancelRemesh?.();
	if (
		!button ||
		reducedMotion.matches ||
		!document.startViewTransition ||
		!('pseudoElement' in KeyframeEffect.prototype)
	) {
		applyTheme();
		return;
	}

	const rect = button.getBoundingClientRect();
	const x = rect.left + rect.width / 2;
	const y = rect.top + rect.height / 2;
	const width = innerWidth;
	const height = innerHeight;
	const band = Math.min(175, width * 0.24);
	const radius = Math.hypot(Math.max(x, width - x), Math.max(y, height - y)) + band;
	const canvas = document.createElement('canvas');
	const ctx = canvas.getContext('2d');
	if (!ctx) {
		applyTheme();
		return;
	}

	const scale = Math.min(devicePixelRatio, 2);
	canvas.width = Math.round(width * scale);
	canvas.height = Math.round(height * scale);
	canvas.className = 'theme-mesh';
	canvas.setAttribute('aria-hidden', 'true');
	ctx.scale(scale, scale);
	const draw = createMesh(ctx, width, height, { x, y }, band);
	const root = document.documentElement;
	const listeners = new AbortController();
	let frame = 0;
	const transition = document.startViewTransition(() => {
		// Read the latest preference even if a second click skipped this capture.
		applyTheme();
		if (listeners.signal.aborted) return;
		root.classList.add('remeshing');
		document.body.append(canvas);
	});

	function cleanup() {
		if (listeners.signal.aborted) return;
		listeners.abort();
		cancelAnimationFrame(frame);
		canvas.remove();
		root.classList.remove('remeshing');
		cancelRemesh = undefined;
	}

	function cancel() {
		transition.skipTransition();
		cleanup();
	}

	cancelRemesh = cancel;
	const { signal } = listeners;
	window.addEventListener('resize', cancel, { signal });
	window.addEventListener('pagehide', cancel, { signal });
	reducedMotion.addEventListener('change', cancel, { signal });
	transition.finished.then(cleanup, cleanup);
	transition.ready.then(() => {
		if (signal.aborted) return;
		// Ignore pending scroll events from bringing the mobile picker into view.
		window.addEventListener('scroll', cancel, { signal, capture: true });
		const circle = (r: number) => `circle(${r}px at ${x}px ${y}px)`;
		const reveal = root.animate(
			{ clipPath: [circle(0), circle(radius)] },
			{
				pseudoElement: '::view-transition-new(root)',
				duration: 1500,
				// Smoothstep, matching the theme lab's moving refinement front.
				easing: 'cubic-bezier(0.333333, 0, 0.666667, 1)',
				fill: 'backwards',
			},
		);
		signal.addEventListener('abort', () => reveal.cancel(), { once: true });
		// Use the reveal's clock so the mesh stays on its edge even on slow frames.
		function paint() {
			const progress = reveal.effect?.getComputedTiming().progress ?? 0;
			draw(radius * progress);
			if (progress < 1) frame = requestAnimationFrame(paint);
		}
		paint();
	}).catch(cancel);
}

function midpoint(a: Point, b: Point): Point {
	return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
}

function createMesh(
	ctx: CanvasRenderingContext2D,
	width: number,
	height: number,
	origin: Point,
	band: number,
) {
	const size = Math.min(92, Math.max(50, width / 14));
	const rowHeight = size * 0.86;
	// Adjacent triangles share the same slightly irregular grid for the entire sweep.
	const rows = Array.from({ length: Math.ceil(height / rowHeight) + 3 }, (_, row) =>
		Array.from({ length: Math.ceil(width / size) + 3 }, (_, col) => ({
			x: (col - 1 + (row % 2) * 0.5 + 0.09 * Math.sin(row * 11 + col * 37)) * size,
			y: (row - 1 + 0.1 * Math.sin(row * 23 - col * 13)) * rowHeight,
		})),
	);

	function triangle(a: Point, b: Point, c: Point, radius: number, level = 0) {
		const dx = (a.x + b.x + c.x) / 3 - origin.x;
		const dy = (a.y + b.y + c.y) / 3 - origin.y;
		const offset = Math.hypot(dx, dy) - radius;
		const distance = Math.abs(offset);
		if (distance >= band) return;

		// Split a coarse triangle into four, then split again near the wavefront.
		if (level < 2 && distance < band * (level === 0 ? 0.74 : 0.29)) {
			const ab = midpoint(a, b);
			const bc = midpoint(b, c);
			const ca = midpoint(c, a);
			triangle(a, ab, ca, radius, level + 1);
			triangle(ab, b, bc, radius, level + 1);
			triangle(ca, bc, c, radius, level + 1);
			triangle(ab, bc, ca, radius, level + 1);
			return;
		}

		ctx.globalAlpha = 1 - distance / band;
		ctx.beginPath();
		ctx.moveTo(a.x, a.y);
		ctx.lineTo(b.x, b.y);
		ctx.lineTo(c.x, c.y);
		ctx.closePath();
		ctx.fillStyle = level === 2 ? (offset > 0 ? '#154185db' : '#0c86bbb0') : '#3c6ee834';
		ctx.fill();
		ctx.strokeStyle = offset > 0 ? '#53d6fc' : '#84aaff';
		ctx.stroke();
		if (level === 2) {
			ctx.beginPath();
			ctx.arc(a.x, a.y, 1.5, 0, Math.PI * 2);
			ctx.fillStyle = '#edfbff';
			ctx.fill();
		}
	}

	return (radius: number) => {
		ctx.clearRect(0, 0, width, height);
		for (let j = 0; j < rows.length - 1; j++) {
			const top = rows[j];
			const bottom = rows[j + 1];
			for (let i = 0; i < top.length - 1; i++) {
				triangle(top[i], top[i + 1], bottom[i + (j % 2)], radius);
				triangle(bottom[i], bottom[i + 1], top[i + 1 - (j % 2)], radius);
			}
		}
	};
}
