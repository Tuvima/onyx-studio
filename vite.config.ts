/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// Tauri expects a fixed dev port (see src-tauri/tauri.conf.json devUrl).
export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  // P42: the Python sandbox is its own page (sandbox.html, served only on the sandbox's own address by the
  // app) with its scripts kept apart under sandbox/, the only scripts that address serves.
  build: {
    // No shared helper file between the app and the sandbox page (the sandbox address can't serve it).
    modulePreload: { polyfill: false },
    rollupOptions: {
      input: { main: "index.html", sandbox: "sandbox.html" },
      output: {
        entryFileNames: (chunk) => (chunk.name === "sandbox" ? "sandbox/[name]-[hash].js" : "assets/[name]-[hash].js"),
      },
    },
  },
  // The worker that runs Python (src/lib/sandbox/worker.ts), a module, also under sandbox/.
  worker: {
    format: "es",
    rollupOptions: { output: { entryFileNames: "sandbox/[name]-[hash].js", chunkFileNames: "sandbox/[name]-[hash].js" } },
  },
  server: {
    port: 1420,
    strictPort: true,
  },
  test: {
    environment: "jsdom",
    setupFiles: ["./src/test-setup.ts"],
    include: ["src/**/*.test.{ts,tsx}", "scripts/*.test.mjs"],
  },
});
