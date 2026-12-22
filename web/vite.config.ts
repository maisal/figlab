import { fileURLToPath } from "node:url";
import preact from "@preact/preset-vite";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [preact()],
  worker: { format: "es" },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    manifest: true,
    assetsInlineLimit: (path) => (path.endsWith(".wasm") ? false : undefined),
    // Keep entry signatures for the production loader and worker tests.
    rolldownOptions: {
      input: [
        "index.html",
        "reference.html",
        "src/bridge.ts",
        "src/language-bridge.ts",
        "wasm/lang.js",
        "wasm/compute.js",
        "wasm/render.js",
      ].map((file) => fileURLToPath(new URL(file, import.meta.url))),
      preserveEntrySignatures: "strict",
    },
  },
  base: "./",
});
