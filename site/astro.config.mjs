import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import { sidebar } from './src/sidebar.mjs';

// Each terminal builds into its own folder: OUT_DIR=dist-a npm run build
const out = process.env.OUT_DIR || 'dist';

export default defineConfig({
  site: 'https://ckagias.github.io',
  base: '/limani',
  trailingSlash: 'always',
  outDir: `./${out}`,
  // The pictures stay in the repository's docs/ and assets/ folders, one level up
  vite: { server: { fs: { allow: ['..'] } } },
  integrations: [
    starlight({
      tableOfContents: false,
      title: 'Limani',
      description: 'How to install, use and undo Limani, a Dock, menu bar and Spotlight for Windows 11.',
      favicon: '/favicon.png',
      sidebar,
      customCss: ['./src/styles/fonts.css', './src/styles/tokens.css', './src/styles/docs.css'],
      components: {
        SiteTitle: './src/components/site/DocsTitle.astro',
        SocialIcons: './src/components/site/DocsLinks.astro',
        ThemeProvider: './src/components/site/ThemeProvider.astro',
        ThemeSelect: './src/components/site/ThemeToggle.astro',
      },
      editLink: { baseUrl: 'https://github.com/ckagias/limani/edit/main/site/' },
      expressiveCode: { defaultProps: { frame: 'none' }, styleOverrides: { borderRadius: '4px' } },
    }),
  ],
});
