# TalosCI Docs

The documentation site at [docs.talosci.com](https://docs.talosci.com), built with [Astro](https://astro.build) and [Starlight](https://starlight.astro.build).

Content lives in `src/content/docs/`:

| Directory | Audience |
| --- | --- |
| `start/` | Installing TalosCI, first repository, core concepts |
| `modelling/` | CAD, CFD and 3D modelling workflows for engineers |
| `development/` | Working on the TalosCI codebase |
| `handbook/` | Engineering handbook (storage, codecs, pipelines, CUDA, benchmarks) |
| `reference/` | CLI, configuration, `talos.yaml`, formats, glossary and agent access |

Interactive handbook demos are Astro components in `src/components/`; their styles are in `src/styles/custom.css`.

The landing page pairs Starlight’s hero with a procedural rear wing. `src/components/Hero.astro` contains the controls and layout. `HeroWing.ts` projects the 3D mesh onto a canvas and handles camera movement and the DRS flap. The heatmap uses illustrative values generated in the browser. It does not display solver results.

## Local development

Requires Node.js 22.23.4 or later.

```bash
cd docs-site
npm ci
npm run dev
```

Open <http://localhost:4321>.

| Command | Purpose |
| --- | --- |
| `npm run dev` | Development server with hot reload |
| `npm run check` | Astro + TypeScript diagnostics |
| `npm run build` | Production static build into `dist/` |
| `npm run preview` | Preview the built site |

## Markdown mirrors for agents

Every built page gets a Markdown alternative at the same path with `.md` instead of the trailing slash, for example `/handbook/foam/` → `/handbook/foam.md`. The build also writes:

- `/index.md` for the home page
- `/llms.txt` — grouped index of every page with its Markdown link and description
- `/llms-full.txt` — every page concatenated into one Markdown file

`scripts/build-markdown.mjs` runs automatically as part of `npm run build`. It converts the built HTML (not the source MDX) after Astro finishes, so the mirrors include rendered components and match published pages. Each page advertises its mirror through `<link rel="alternate" type="text/markdown">` and shows **Markdown** and **Copy page** links in the footer.

## Publishing on Render

The site is a fully static build. Either connect the repository in Render and use these settings:

| Setting | Value |
| --- | --- |
| Root directory | `docs-site` |
| Runtime | Node |
| Build command | `npm ci && npm run build` |
| Publish directory | `dist` |
| Node version | `22.23.4` or later (`docs-site/.node-version` and `NODE_VERSION`) |

Or use the repository-root `render.yaml` blueprint, which defines the same static site with [docs.talosci.com](https://docs.talosci.com) as the custom domain. Render does not create DNS records automatically: point the `docs` subdomain at the Render service using the target Render shows in the dashboard, then wait for the TLS certificate to issue.

The build preserves `/path/` for HTML pages and serves `/path.md` for Markdown mirrors. No SPA rewrite rule is needed. If a host strips `.md` extensions or adds redirects for unknown paths, make sure `.md` and `.txt` files are served as static files with `text/markdown` and `text/plain` content types.
