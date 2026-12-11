import { defineConfig, devices } from '@playwright/test';

// The harness owns both the SPA preview and (in devnet mode) the node process;
// see tests/e2e/run.mjs for the env gate and lifecycle.
const webPort = Number(process.env.STRANGECOIN_WEB_PORT ?? '4173');

export default defineConfig({
  testDir: './tests/e2e',
  timeout: 30_000,
  expect: { timeout: 10_000 },
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: process.env.CI ? [['list'], ['html', { open: 'never', outputFolder: 'playwright-report' }]] : 'list',
  use: {
    baseURL: `http://127.0.0.1:${webPort}`,
    trace: 'retain-on-failure',
    ...devices['Desktop Chrome'],
  },
});
