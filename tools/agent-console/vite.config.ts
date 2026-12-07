import { defineConfig } from 'vitest/config';
import solid from 'vite-plugin-solid';

export default defineConfig({
  plugins: [solid()],
  base: './',
  // Shared kit lives outside this SPA's node_modules ancestry; dedupe makes
  // Vite resolve its SolidJS import from this project's pinned install
  // (ADR-0031 F) while keeping the jsdom/client condition in vitest.
  resolve: { dedupe: ['solid-js'] },
  server: {
    fs: { allow: ['..', '../..', '../../..'] },
    proxy: {
      '/graphql': {
        target: 'http://127.0.0.1:8550',
        changeOrigin: false,
        ws: true,
      },
      '/rpc': {
        target: 'http://127.0.0.1:9002',
        changeOrigin: false,
      },
      '/api': {
        target: 'http://127.0.0.1:8547',
        changeOrigin: false,
      },
    },
  },
  test: {
    environment: 'jsdom',
    globals: true,
    include: ['tests/**/*.test.{ts,tsx}'],
  },
});
