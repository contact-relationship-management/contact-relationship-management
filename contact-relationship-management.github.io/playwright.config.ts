import { defineConfig, devices } from "@playwright/test";

// The built site, served by `vite preview` (the prerendered files, as GitHub Pages would serve them). Another
// project on a shared machine may hold 4173: run with PW_PORT=4189 (or any free port).
const PORT = Number(process.env.PW_PORT ?? 4173);
const PREBUILT = process.env.PW_PREBUILT === "1";
const preview = `pnpm run preview --port ${PORT} --strictPort`;

export default defineConfig({
  testDir: "tests/e2e",
  timeout: 30_000,
  fullyParallel: true,
  use: { baseURL: `http://localhost:${PORT}`, trace: "on-first-retry" },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
  webServer: {
    command: PREBUILT ? preview : `pnpm run build && ${preview}`,
    url: `http://localhost:${PORT}`,
    reuseExistingServer: !process.env.CI && !PREBUILT,
    timeout: 120_000,
  },
});
