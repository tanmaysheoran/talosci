/// <reference types="astro/client" />
/// <reference types="@astrojs/starlight/types" />

declare module 'virtual:starlight/components/EditLink' {
	const Component: import('astro/runtime/server/index.js').AstroComponentFactory;
	export default Component;
}

declare module 'virtual:starlight/components/LastUpdated' {
	const Component: import('astro/runtime/server/index.js').AstroComponentFactory;
	export default Component;
}

declare module 'virtual:starlight/components/Pagination' {
	const Component: import('astro/runtime/server/index.js').AstroComponentFactory;
	export default Component;
}

declare module 'virtual:starlight/user-config' {
	const config: import('@astrojs/starlight/types').StarlightConfig;
	export default config;
}
