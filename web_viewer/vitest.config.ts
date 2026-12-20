import path from 'node:path';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  // Mirror vite's `tsconfigPaths` so tests can import `~/…` like the app.
  resolve: {
    alias: [{ find: /^~\//, replacement: `${path.resolve(import.meta.dirname, 'src')}/` }],
  },
  test: {
    environment: 'node',
    include: ['tests/**/*.test.ts'],
    testTimeout: 60000,
  },
});
