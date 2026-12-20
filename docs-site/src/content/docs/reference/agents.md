---
title: Markdown and agents
description: How to read these docs as Markdown, discover all pages through llms.txt, or fetch the whole site as one file.
sidebar:
  order: 6
---

Every documentation page has a clean Markdown mirror intended for AI agents, command-line reading and offline reference.

## Markdown mirrors

For a page at `/path/to/page/`, the Markdown version is at `/path/to/page.md`:

```text
https://docs.talosci.com/handbook/foam/   →  https://docs.talosci.com/handbook/foam.md
https://docs.talosci.com/start/           →  https://docs.talosci.com/start.md
https://docs.talosci.com/                 →  https://docs.talosci.com/index.md
```

Each mirror:

- starts with the page title, description and canonical URL;
- uses standard Markdown headings, tables, fenced code blocks and images;
- resolves internal links to other Markdown mirrors and assets to absolute URLs;
- omits site navigation and interactive controls.

The same URL works in a browser. At the bottom of every page, use **Markdown** to open the mirror or **Copy page** to copy it to the clipboard.

## Discovery files

| File | Contents |
| --- | --- |
| [`/llms.txt`](/llms.txt) | A grouped index of every page with its Markdown link and description |
| [`/llms-full.txt`](/llms-full.txt) | The complete documentation concatenated into one Markdown file |
| [`/index.md`](/index.md) | The home page as Markdown |

Each page’s HTML also declares its Markdown mirror with:

```html
<link rel="alternate" type="text/markdown" href="/path/to/page.md">
```

## Example prompts

Point an agent at a specific page when the task is narrow:

```text
Read https://docs.talosci.com/handbook/foam.md and explain why a points-only revision
does not always need a new topology patch.
```

Or give it the index and let it fetch only the pages it needs:

```text
Use https://docs.talosci.com/llms.txt to find the relevant TalosCI pages, then read their
.md versions before proposing commands. Do not invent CLI flags that are not in the docs.
```

The Markdown files are generated from the same built pages as the HTML during each site build, so they track the published documentation.
