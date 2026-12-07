import { defineConfig } from 'vitest/config';
import solid from 'vite-plugin-solid';

export default defineConfig({
  plugins: [solid()],
  base: './',
  // Shared kit lives outside this SPA's node_modules ancestry; dedupe makes
  // Vite resolve its SolidJS import from this project's pinned install
  // (ADR-0036 Amendment B).
  resolve: { dedupe: ['solid-js'] },
  server: {
    fs: { allow: ['..', '../..', '../../..'] },
    proxy: {
      '/fund': {
        target: 'http://127.0.0.1:8548',
        changeOrigin: false,
      },
      '/status': {
        target: 'http://127.0.0.1:8548',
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
