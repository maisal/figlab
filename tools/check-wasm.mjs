// Exercise the production loaders and their default asset URLs under Node.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

const dist = new URL("../web/dist/", import.meta.url);
const manifest = JSON.parse(await readFile(new URL(".vite/manifest.json", dist), "utf8"));
const memories = new Set();

for (const name of ["compute", "render"]) {
  const loader = new URL(manifest[`wasm/${name}.js`].file, dist);
  const wasm = new URL(manifest[`wasm/${name}_bg.wasm`].file, dist);
  // Node cannot fetch file: URLs. Serve only the expected file to the loader.
  globalThis.fetch = async (url) => {
    assert.equal(String(url), wasm.href);
    return new Response(await readFile(wasm), { headers: { "Content-Type": "application/wasm" } });
  };
  const module = await import(loader);
  const { memory } = await module.default();
  assert.equal(module.package_name(), `figlab-wasm-${name}`);
  assert.ok(memory instanceof WebAssembly.Memory);
  memories.add(memory);
}

assert.equal(memories.size, 2, "the two modules must have separate memories");
console.log("compute and render wasm modules loaded");
