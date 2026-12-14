import { tanstackStart } from '@tanstack/react-start/plugin/vite';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vite';
import viteReact from '@vitejs/plugin-react';

// The app is served from GitHub Pages under /atrain/app/ (see plan §7).
const base = process.env.ATRAIN_WEB_BASE ?? '/atrain/app/';

export default defineConfig({
  base,
  server: { port: 5173 },
  resolve: { tsconfigPaths: true },
  plugins: [
    tailwindcss(),
    tanstackStart({
      spa: {
        enabled: true,
        prerender: { crawlLinks: true },
      },
      prerender: { failOnError: false },
    }),
    viteReact(),
  ],
});
