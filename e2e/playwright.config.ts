import { defineConfig, devices } from '@playwright/test';

// The demo household is in America/Chicago, and the specs work out "this week" from the clock.
// Run Node (and the workers it starts) and the browser in that zone too, as a real family's
// machine would be. Otherwise a UTC runner on a Sunday evening in Chicago is already in the next
// week and the specs make blocks the week view does not show.
const HOUSEHOLD_TZ = 'America/Chicago';
process.env.TZ = HOUSEHOLD_TZ;

export default defineConfig({
  testDir: '.',
  testMatch: '*.spec.ts',
  globalSetup: './global-setup.ts',
  fullyParallel: false,
  workers: 1,
  timeout: 60_000,
  reporter: process.env.CI ? 'github' : 'list',
  use: {
    ...devices['Desktop Chrome'],
    headless: true,
    trace: 'retain-on-failure',
    timezoneId: HOUSEHOLD_TZ,
  },
});
