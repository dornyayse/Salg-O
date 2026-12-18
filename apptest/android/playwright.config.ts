import { defineConfig } from "@playwright/test";

// One emulator, one app: the tests share it and run in order.
export default defineConfig({
  testDir: ".",
  workers: 1,
  fullyParallel: false,
  timeout: 60_000,
  reporter: "list",
});
