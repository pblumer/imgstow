import { defineConfig } from '@playwright/test';

// End-to-end tests against a real imgstow server (QA-04). Each spec file starts
// its own server with a fresh data folder and a copy of the reproducible media
// in tests/fixtures/media (see support/server.ts). The server binary must be
// built first (`cargo build -p imgstow-server`) with the web UI in
// apps/web/dist (`npm run build` there).
export default defineConfig({
  testDir: './specs',
  // Files run in parallel; the steps of one file share a server and a page.
  fullyParallel: false,
  workers: process.env.CI ? 2 : 4,
  forbidOnly: !!process.env.CI,
  retries: 0,
  timeout: 60_000,
  expect: { timeout: 15_000 },
  reporter: 'list',
  use: {
    browserName: 'chromium',
    locale: 'en-US',
    viewport: { width: 1400, height: 860 },
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
    launchOptions: {
      // A system Chromium can be used instead of Playwright's download.
      executablePath: process.env.IMGSTOW_E2E_CHROMIUM || undefined,
    },
  },
});
