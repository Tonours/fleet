import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: './tests',
  // Each test opens its own page over its own simulated daemon.
  fullyParallel: true,
  // A test spends much of its time waiting, so CI runs more of them than it has cores.
  workers: process.env.CI ? '150%' : undefined,
  use: {
    browserName: 'chromium',
    launchOptions: { executablePath: process.env.CHROMIUM_PATH },
  },
});
