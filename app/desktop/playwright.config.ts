import { defineConfig } from '@playwright/test';

const ci = !!process.env.CI;

export default defineConfig({
  testDir: './tests',
  // Node runs these files in isolation. Importing them again here shares their globals.
  testIgnore: '**/*.test.mjs',
  // Each test opens its own page over its own simulated daemon.
  fullyParallel: true,
  // A test spends much of its time waiting, so CI runs more of them than it has cores.
  workers: ci ? '150%' : undefined,
  // One `test.only` left behind would pass for the whole suite.
  forbidOnly: ci,
  // What failed is played again alone, once all the others are done: if it passes then, the test is at fault more than
  // the change. CI stays red either way.
  retries: ci ? 1 : 0,
  retryStrategy: 'isolated',
  failOnFlakyTests: ci,
  // A window that no longer opens fails everything: these are enough to see it.
  maxFailures: ci ? 30 : 0,
  // Before the job runs out of time, so that what the tests left is still kept.
  globalTimeout: ci ? 26 * 60_000 : 0,
  reporter: ci ? [['dot'], ['github']] : 'list',
  use: {
    trace: ci ? { mode: 'retain-on-failure-and-retries', screenshots: false } : 'off',
    browserName: 'chromium',
    // A test measures where things stand, not the 180 ms they take to get there. The tests of the motion ask for it.
    contextOptions: { reducedMotion: 'reduce' },
    launchOptions: { executablePath: process.env.CHROMIUM_PATH },
  },
});
