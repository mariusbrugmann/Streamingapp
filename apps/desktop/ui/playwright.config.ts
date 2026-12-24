import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "tests",
  fullyParallel: true,
  forbidOnly: !!process.env["CI"],
  // The tests mostly wait for the mock, so every processor can take one.
  workers: "100%",
  timeout: 20_000,
  expect: { timeout: 5000 },
  use: { baseURL: "http://localhost:4173", viewport: { width: 1280, height: 720 } },
  webServer: {
    command: "npx vite build --mode mock --logLevel warn && npx vite preview --mode mock",
    url: "http://localhost:4173",
    reuseExistingServer: false,
    timeout: 20_000,
  },
});
