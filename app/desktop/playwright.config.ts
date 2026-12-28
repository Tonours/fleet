import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: './tests',
  // Each test opens its own page over its own simulated daemon.
  fullyParallel: true,
  // A test spends much of its time waiting, so CI runs more of them than it has cores.
  workers: process.env.CI ? '150%' : undefined,
  use: {
    browserName: 'chromium',
    // A test measures where things stand, not the 160 ms they take to get there. The tests of the motion ask for it.
    contextOptions: { reducedMotion: 'reduce' },
    launchOptions: { executablePath: process.env.CHROMIUM_PATH },
  },
});
