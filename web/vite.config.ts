import { defineConfig } from 'vite';

export default defineConfig({
  // Relative URLs, so that the page works in any directory of a server.
  base: './',
  // The processor and the examples are outside of this directory.
  server: { fs: { allow: ['..'] } },
  build: { target: 'esnext' },
});
