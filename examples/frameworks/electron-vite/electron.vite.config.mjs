import { defineConfig } from "electron-vite";

// The renderer's dev server port comes from the check (EXAMPLE_PORT), so two copies can run.
export default defineConfig({
  main: {},
  preload: {},
  renderer: { server: { host: "127.0.0.1", port: Number(process.env.EXAMPLE_PORT || 5173), strictPort: true } },
});
