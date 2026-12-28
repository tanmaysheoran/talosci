// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

export default defineConfig({
	site: 'https://docs.talosci.com',
	vite: {
		server: {
			allowedHosts: ['debian'],
		},
		preview: {
			allowedHosts: ['debian'],
		},
	},
	integrations: [
		starlight({
			title: 'TalosCI Docs',
			description:
				'Guides and reference for TalosCI: version control, CAD and CFD workflows, simulation pipelines, and the engineering handbook.',
			logo: {
				src: './src/assets/mark.svg',
				alt: 'TalosCI',
			},
			favicon: '/favicon.svg',
			social: [
				{
					icon: 'github',
					label: 'GitHub',
					href: 'https://github.com/tanmaysheoran/talosci',
				},
				{
					icon: 'email',
					label: 'hello@talosci.com',
					href: 'mailto:hello@talosci.com',
				},
			],
			editLink: {
				baseUrl: 'https://github.com/tanmaysheoran/talosci/edit/main/docs-site/',
			},
			customCss: ['./src/styles/custom.css'],
			components: {
				Head: './src/components/Head.astro',
				Footer: './src/components/Footer.astro',
				Hero: './src/components/Hero.astro',
				ThemeSelect: './src/components/ThemeSelect.astro',
			},
			sidebar: [
				{
					label: 'Start here',
					items: [{ autogenerate: { directory: 'start' } }],
				},
				{
					label: 'CFD & 3D modelling',
					items: [{ autogenerate: { directory: 'modelling' } }],
				},
				{
					label: 'Software development',
					items: [{ autogenerate: { directory: 'development' } }],
				},
				{
					label: 'Engineering handbook',
					items: [{ autogenerate: { directory: 'handbook' } }],
				},
				{
					label: 'Reference',
					items: [{ autogenerate: { directory: 'reference' } }],
				},
			],
			head: [
				{
					tag: 'meta',
					attrs: { property: 'og:site_name', content: 'TalosCI Docs' },
				},
				{
					tag: 'meta',
					attrs: { name: 'theme-color', content: '#07080b' },
				},
			],
		}),
	],
});
