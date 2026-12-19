# Design system — How TalosCI works

`docs/how-talosci-works.html` is a self-contained, local Read-mode technical note. It inherits the TalosCI site's visual world rather than introducing a new one.

## World

- **Masthead:** `#07080b` carbon ground with a faint drafting grid, a blue radial wash, Instrument Sans title, and an inline ice-blue (`#8cb4ff`) dimensioned rear-wing section with an orange (`#ffb35c`) 22° edit.
- **Article:** alabaster `#f5f6f9` reading field, white `#ffffff` figures/cards, ink `#0b0e14`, secondary ink `#4a5468`, blue accent `#2563eb` / `#1d4ed8`, deep orange `#ad4b07` for warnings and deltas.
- **Type:** Instrument Sans 500/600 for display and body; DM Mono for measurements, dimensions, labels, tables, code and controls. Both WOFF2 files from `site/fonts/` are embedded as data URIs, so the document has no network dependencies.
- **Layout:** sticky contents rail with 16 numbered sections across two parts; single column at tablet/mobile with a collapsible contents block. Tables scroll horizontally on narrow screens.
- **Diagrams:** hand-built inline SVG (hero wing section, wing plan view), HTML/CSS anatomy, stream packing and four-stage DAG diagrams. No raster images are shipped.

## Interaction and motion

- An 18° → 22° wing-section draw-on in the masthead (one authored entrance; disabled under `prefers-reduced-motion`).
- The “What recomputes?” lab switches between four measured states (flap edit, mass change, `base_cd` change, unchanged rerun), updating stage state, ATR spend, explanation and `aria-pressed`.
- Sticky rail highlights the section in view via `IntersectionObserver`.

## Provenance

- No raster assets were produced or embedded. All drawings are inline SVG generated for this page; fonts are embedded from `site/fonts/` (Instrument Sans and DM Mono, each with its OFL license file in the same directory).
- All measurements, commands, hashes and equations come from the repository's `fsae-rear-wing` example, its docs/specs, and local scratch runs recorded during the write-up. The 300k-triangle reuse figures are from `docs/spec/mesh-cells-v1.md`; the OpenFOAM points delta is from `corpus/README.md` and is labelled experimental/opt-in.
