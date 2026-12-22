import { fileURLToPath } from "node:url";
import preact from "@preact/preset-vite";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [preact()],
  build: {
    outDir: "dist",
    emptyOutDir: true,
    manifest: true,
    assetsInlineLimit: (path) => (path.endsWith(".wasm") ? false : undefined),
    // Keep both loaders as entries until the worker and UI import them.
    rolldownOptions: {
      input: ["index.html", "wasm/compute.js", "wasm/render.js"].map((file) =>
        fileURLToPath(new URL(file, import.meta.url)),
      ),
      preserveEntrySignatures: "strict",
    },
  },
  base: "./",
});
