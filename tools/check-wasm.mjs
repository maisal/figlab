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
  if (name === "compute") {
    const data = await readFile(new URL("../tests/import/datetime.csv", import.meta.url));
    const input = new module.CsvInput(data.length);
    new Uint8Array(memory.buffer, input.address(), data.length).set(data);
    const samples = input.finish("datetime.csv", 0n);
    try {
      const paths = JSON.stringify([["root.timestamp", "root.pressure"], ["timestamp", "temperature"]]);
      const counts = new Uint32Array(2);
      const full = samples.points(paths, counts, 640);
      const svg = samples.points(paths, counts, 0, 170);
      assert.deepEqual([...counts], [24, 24]);
      const view = (min, max) => samples.screen_points(paths, counts, 640, min, max);
      assert.deepEqual([...view(3601, 7199)], [3600, 1011.9, 7200, 1012.8, 3600, 20.73, 7200, 21.56]);
      assert.deepEqual([...counts], [2, 2]);
      assert.deepEqual([...view(1e-10, 2e-10)], [0, 1012.8, 3600, 1011.9, 0, 20.07, 3600, 20.73]);
      for (const [min, max] of [[2, 1], [0, 0], [NaN, 1], [-Infinity, 0], [1, Infinity]]) {
        assert.throws(() => view(min, max), /E5007.*invalid x range/);
      }
      assert.throws(() => samples.screen_points(paths, counts, 0, 0, 1), /E5007.*invalid plot resolution/);
      assert.throws(() => samples.screen_points(paths, new Uint32Array(1), 1, 0, 1), /one count per line/);
      const scaled = (min, max) => samples.scaled_points(paths, counts, 640, min, max, true, true);
      assert.deepEqual([...scaled(3.6, 3.7)], [3600, 1011.9, 7200, 1012.8, 3600, 20.73, 7200, 21.56]);
      assert.deepEqual([...counts], [2, 2]);
      assert.equal(scaled()[0], 3600);
      assert.deepEqual([...counts], [23, 23]);
      for (const [min, max] of [[1, undefined], [undefined, 2], [NaN, 1], [2, 1]]) {
        assert.throws(() => scaled(min, max), /E5007.*invalid x range/);
      }
      assert.deepEqual(samples.points(paths, counts, 0, 170), svg);
      assert.deepEqual(samples.points(paths, counts, 640), full);
    } finally {
      samples.free();
    }
    const bytes = new TextEncoder().encode("x,y\n0,4\n1,2\n2,0\n3,1\n4,-2\n5,3\n");
    const raw = new module.CsvInput(bytes.length);
    new Uint8Array(memory.buffer, raw.address(), bytes.length).set(bytes);
    const line = raw.finish("log.csv", 0n);
    try {
      const paths = JSON.stringify([["x", "y"]]);
      const counts = new Uint32Array(1);
      const scaled = (x, y) => line.scaled_points(paths, counts, 100, undefined, undefined, x, y);
      assert.deepEqual([...scaled(true, true)], [1, 2, NaN, NaN, 3, 1, NaN, NaN, 5, 3]);
      assert.equal(counts[0], 5);
      assert.deepEqual([...scaled(true, false)], [1, 2, 2, 0, 3, 1, 4, -2, 5, 3]);
      assert.deepEqual([...scaled(false, true)], [0, 4, 1, 2, NaN, NaN, 3, 1, NaN, NaN, 5, 3]);
      assert.deepEqual(scaled(false, false), line.points(paths, counts, 100));
    } finally {
      line.free();
    }
  }
}

assert.equal(memories.size, 2, "the two modules must have separate memories");
console.log("compute and render wasm modules loaded");
