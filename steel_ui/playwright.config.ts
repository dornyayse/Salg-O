import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./tests",
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 2 : 0,
  workers: process.env.CI ? 1 : undefined,
  reporter: "html",
  use: {
    // Use localhost for local testing
    baseURL: "http://localhost:8080",
    trace: "on-first-retry",
  },
  projects: [
    {
      name: "chromium",
      use: { ...(process.env.CI ? { headless: true } : {}), baseURL: "http://localhost:8080" },
    },
    {
      name: "firefox",
      use: { ...(process.env.CI ? { headless: true } : {}), baseURL: "http://localhost:8080" },
    },
    {
      name: "webkit",
      use: { ...(process.env.CI ? { headless: true } : {}), baseURL: "http://localhost:8080" },
    },
  ],
});
