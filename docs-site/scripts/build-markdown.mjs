import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import * as cheerio from 'cheerio';
import TurndownService from 'turndown';
import turndownPluginGfm from 'turndown-plugin-gfm';

const { gfm } = turndownPluginGfm;
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const dist = path.join(root, 'dist');
const SITE = 'https://docs.talosci.com';
const SITE_DESCRIPTION =
	'Guides and reference for TalosCI: version control, CAD and CFD workflows, simulation pipelines, and the engineering handbook.';

const GROUPS = [
	{ label: 'Overview', prefix: '/' },
	{ label: 'Start here', prefix: '/start/' },
	{ label: 'CFD & 3D modelling', prefix: '/modelling/' },
	{ label: 'Software development', prefix: '/development/' },
	{ label: 'Engineering handbook', prefix: '/handbook/' },
	{ label: 'Reference', prefix: '/reference/' },
];

const normalizePath = (pathname) => {
	if (!pathname || pathname === '/') return '/';
	return `${pathname.replace(/\/+$/, '')}/`;
};

async function findIndexPages(dir) {
	const entries = await readdir(dir, { withFileTypes: true });
	const files = [];
	for (const entry of entries) {
		const full = path.join(dir, entry.name);
		if (entry.isDirectory()) {
			files.push(...(await findIndexPages(full)));
		} else if (entry.isFile() && entry.name === 'index.html') {
			files.push(full);
		}
	}
	return files;
}

const turndown = new TurndownService({
	headingStyle: 'atx',
	codeBlockStyle: 'fenced',
	bulletListMarker: '-',
	emDelimiter: '*',
	strongDelimiter: '**',
	linkStyle: 'inlined',
});
turndown.use(gfm);
turndown.keep(['details', 'summary']);
turndown.addRule('starlightAside', {
	filter: (node) => node.nodeName === 'ASIDE' && node.classList.contains('starlight-aside'),
	replacement: (content) => {
		const lines = content
			.trim()
			.split('\n')
			.map((line) => (line ? `> ${line}` : '>'));
		return `\n\n${lines.join('\n')}\n\n`;
	},
});

const indexFiles = await findIndexPages(dist);
const pages = [];

for (const file of indexFiles) {
	const html = await readFile(file, 'utf8');
	const $ = cheerio.load(html);
	const relativeDir = path.relative(dist, path.dirname(file));
	const dir = relativeDir === '.' ? '' : relativeDir.split(path.sep).join('/');
	const urlPath = dir ? `/${dir}/` : '/';
	const mdRel = dir ? `${dir}.md` : 'index.md';
	const title =
		$('main h1').first().text().trim() ||
		$('meta[property="og:title"]').attr('content')?.trim() ||
		$('title').text().split('|')[0].trim();
	const description = $('meta[name="description"]').attr('content')?.trim() ?? '';

	pages.push({
		html,
		file,
		dir,
		urlPath,
		url: `${SITE}${urlPath}`,
		mdRel,
		mdUrl: `${SITE}/${mdRel}`,
		title,
		description,
		body: '',
		order: Number.MAX_SAFE_INTEGER,
	});
}

const pagesByPath = new Map(pages.map((page) => [normalizePath(page.urlPath), page]));

// Use the rendered sidebar order for llms.txt when available.
const sidebarPage = pages.find((page) => page.html.includes('starlight__sidebar'));
if (sidebarPage) {
	const $ = cheerio.load(sidebarPage.html);
	const sidebarLinks = $('#starlight__sidebar nav a[href^="/"], nav[aria-label="Main"] a[href^="/"]');
	sidebarLinks.each((index, element) => {
		const href = $(element).attr('href');
		if (!href) return;
		const match = pagesByPath.get(normalizePath(href.split('#')[0]));
		if (match && match.order === Number.MAX_SAFE_INTEGER) match.order = index;
	});
}

const groupFor = (page) => {
	if (page.urlPath === '/') return 'Overview';
	const group = GROUPS.find((item) => item.prefix !== '/' && page.urlPath.startsWith(item.prefix));
	return group?.label ?? 'More';
};

for (const page of pages) {
	const $ = cheerio.load(page.html);
	const main = $('main').first();
	const content = main.find('.sl-markdown-content').first();

	// Expressive Code wraps highlighted lines in spans. Rebuild plain <pre><code>
	// blocks before Turndown so code fences survive with their original text.
	content.find('figure.frame').each((_, element) => {
		const figure = $(element);
		const pre = figure.find('pre').first();
		if (!pre.length) return;
		const language = pre.attr('data-language')?.trim() || 'text';
		const lines = pre
			.find('.ec-line')
			.map((__, line) => {
				const code = $(line).find('.code').first();
				return code.length ? code.text() : $(line).text();
			})
			.get();
		const text = lines.length > 0 ? lines.join('\n') : pre.text();
		const code = $('<code></code>').addClass(`language-${language}`).text(text);
		const plainPre = $('<pre></pre>').append(code);
		figure.replaceWith(plainPre);
	});

	content
		.find(
			'script, style, svg, button, select, label, .sr-only, .sl-anchor-link, [data-md-ignore], .md-actions, .copy',
		)
		.remove();
	content.find('h1').each((_, element) => {
		if ($(element).text().trim() === page.title) $(element).remove();
	});

	// The repository chapter's `.tree` stacks label/description pairs visually.
	content.find('.tree').each((_, element) => {
		const list = $('<ul></ul>');
		$(element)
			.children('div')
			.each((__, item) => {
				const label = $(item).find('b, strong').first().text().trim();
				const detail = $(item).find('span').first().text().trim();
				const li = $('<li></li>').append($('<strong></strong>').text(label));
				if (detail) li.append($('<span></span>').text(` — ${detail}`));
				list.append(li);
			});
		$(element).replaceWith(list);
	});

	// Source-path footnotes are wrapped in inline code so underscores are not
	// mistaken for Markdown emphasis.
	content.find('.source-note').each((_, element) => {
		const note = $(element);
		const text = note.text().trim();
		if (!text) {
			note.remove();
			return;
		}
		if (!text.includes('/')) {
			note.replaceWith($('<p></p>').append($('<em></em>').text(text)));
			return;
		}
		const paragraph = $('<p></p>');
		paragraph.append($('<span></span>').text('Source: '));
		text.split(' · ').forEach((part, index) => {
			if (index > 0) paragraph.append($('<span></span>').text(' · '));
			const node = part.includes('/') || /\.\w+$/.test(part) ? $('<code></code>') : $('<span></span>');
			paragraph.append(node.text(part));
		});
		note.replaceWith(paragraph);
	});

	// The home page card grid needs block-level separators to survive conversion.
	content.find('.doc-card').each((_, element) => {
		const card = $(element);
		const href = card.attr('href') ?? '';
		const title = card.find('strong').first().text().trim();
		const description = card.find('span').first().text().trim();
		const callToAction = card.find('em').first().text().trim();
		card.replaceWith(
			`<p><a href="${href}"><strong>${title}</strong></a> — ${description}${
				callToAction ? ` <em>${callToAction}</em>` : ''
			}</p>`,
		);
	});

	content.find('a[href]').each((_, element) => {
		const href = $(element).attr('href');
		if (!href || href.startsWith('#')) return;
		try {
			const url = new URL(href, page.url);
			if (url.origin === SITE) {
				const linkedPage = pagesByPath.get(normalizePath(url.pathname));
				if (linkedPage) {
					$(element).attr('href', `${linkedPage.mdUrl}${url.hash}`);
					return;
				}
				$(element).attr('href', `${SITE}${url.pathname}${url.search}${url.hash}`);
				return;
			}
			$(element).attr('href', url.href);
		} catch {
			// Leave malformed links untouched.
		}
	});

	content.find('img[src]').each((_, element) => {
		const src = $(element).attr('src');
		if (!src) return;
		try {
			$(element).attr('src', new URL(src, page.url).href);
		} catch {
			// Leave malformed image paths untouched.
		}
	});

	let body = turndown.turndown(content.html() ?? '');
	body = body
		.replace(/^(#{1,6}\s+\d+)\\./gm, '$1.')
		.replace(/\n{3,}/g, '\n\n')
		.trim();
	page.body = body;

	const frontmatter = [
		'---',
		`title: ${JSON.stringify(page.title)}`,
		`description: ${JSON.stringify(page.description)}`,
		`url: ${JSON.stringify(page.url)}`,
		'---',
		'',
		`# ${page.title}`,
		'',
		`> Markdown version of ${page.url} for agents and offline reading.`,
		'',
		body,
		'',
	].join('\n');

	const target = path.join(dist, page.mdRel);
	await mkdir(path.dirname(target), { recursive: true });
	await writeFile(target, frontmatter, 'utf8');
}

const orderedPages = [...pages].sort((a, b) => {
	const groupA = GROUPS.findIndex((group) => group.label === groupFor(a));
	const groupB = GROUPS.findIndex((group) => group.label === groupFor(b));
	const orderA = groupA === -1 ? GROUPS.length : groupA;
	const orderB = groupB === -1 ? GROUPS.length : groupB;
	if (orderA !== orderB) return orderA - orderB;
	if (a.order !== b.order) return a.order - b.order;
	return a.title.localeCompare(b.title);
});

const llmsSections = [];
let currentGroup = '';
for (const page of orderedPages) {
	const group = groupFor(page);
	if (group !== currentGroup) {
		if (llmsSections.length > 0) llmsSections.push('');
		currentGroup = group;
		llmsSections.push(`## ${group}`, '');
	}
	llmsSections.push(`- [${page.title}](${page.mdUrl}): ${page.description}`);
}
llmsSections.push('');

const llmsTxt = [
	'# TalosCI Docs',
	'',
	`> ${SITE_DESCRIPTION}`,
	'',
	'Every documentation page has a Markdown alternative for agents and offline reading: remove the trailing slash from the page URL and append `.md`, or follow the `.md` links below.',
	'',
	...llmsSections,
	'## Optional',
	'',
	'- [Full documentation in one file](https://docs.talosci.com/llms-full.txt): Every page, concatenated as Markdown.',
	'',
].join('\n');

const llmsFull = [
	'# TalosCI Docs — Full Documentation',
	'',
	`> ${SITE_DESCRIPTION}`,
	'',
	...orderedPages.flatMap((page) => [
		`# ${page.title}`,
		'',
		`Source: ${page.url}`,
		'',
		page.body,
		'',
		'---',
		'',
	]),
].join('\n');

await writeFile(path.join(dist, 'llms.txt'), llmsTxt, 'utf8');
await writeFile(path.join(dist, 'llms-full.txt'), llmsFull, 'utf8');

console.log(`Markdown: ${pages.length} page mirrors, llms.txt, llms-full.txt`);
