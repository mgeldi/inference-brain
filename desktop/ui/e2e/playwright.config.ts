import { defineConfig, devices } from '@playwright/test';

// Runs against the fixture build (`pnpm build:fixture`) served by `vite preview`: no Tauri, no
// daemon. Chromium only: the Playwright browsers on the machine are Chromium (no WebKit); the
// real-window smoke covers WebKitGTK. @playwright/test is pinned to 1.61.1 because that release
// wants Chromium revision 1228, the one installed in ~/.cache/ms-playwright (newer ones want newer
// builds); bump both together. Assertions only, no committed pixel baselines.
// IB_E2E_PORT moves the preview server when the default port is taken.
const PORT = process.env.IB_E2E_PORT ?? '4317';

export default defineConfig({
  testDir: '.',
  testMatch: '**/*.spec.ts',
  outputDir: '../test-results',
  fullyParallel: true,
  forbidOnly: true,
  reporter: [['list']],
  use: {
    ...devices['Desktop Chrome'],
    baseURL: `http://127.0.0.1:${PORT}`,
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: 1,
    serviceWorkers: 'block',
  },
  projects: [{ name: 'chromium' }],
  webServer: {
    command: `pnpm exec vite preview --outDir dist-fixture --port ${PORT} --strictPort`,
    cwd: '..',
    url: `http://127.0.0.1:${PORT}`,
    reuseExistingServer: false,
    timeout: 30_000,
  },
});
