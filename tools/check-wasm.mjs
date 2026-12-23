// Exercise the production loaders and their default asset URLs under Node.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

const dist = new URL("../web/dist/", import.meta.url);
const manifest = JSON.parse(await readFile(new URL(".vite/manifest.json", dist), "utf8"));
const memories = new Set();

for (const name of ["compute", "render", "lang"]) {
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
    const session = new module.FunctionSession();
    const files = new module.FunctionFiles();
    try {
      const add = (file, text) => files.add(file, new TextEncoder().encode(text));
      const budget = session.procedure_budget();
      const estimate = module.FunctionSession.procedure_memory;
      assert.equal(estimate(0), 4096);
      assert.equal(estimate(65_547), 65_547 * 512 + 4096);
      for (const bad of [2 ** 32, 2 ** 24, -1, 0.5, NaN, Infinity])
        assert.equal(estimate(bad), undefined);
      // A long flat expression can need a syntax node per input byte.
      const dense = "fn f(x) = x" + "+1".repeat(32_768);
      const before = memory.buffer.byteLength;
      add("dense.figf", dense);
      assert.equal(JSON.parse(session.replace(files))[0].path, "f");
      assert.ok(memory.buffer.byteLength - before <= estimate(dense.length));
      assert.equal(session.replace(files), "[]");
      const source = "fn twice(x) = 2*x";
      add("math.figf", source);
      const accepted = session.replace(files);
      assert.equal(session.procedure_budget(), budget - estimate(source.length));
      assert.deepEqual(JSON.parse(accepted), [
        { kind: "function", path: "twice", inputs: ["x"], params: [], help: "fn twice(x)\n" },
      ]);
      add("math.figf", "fn twice(x) = twice(x)");
      assert.throws(() => session.replace(files), /E3011/);
      assert.equal(session.index(), accepted);
      // This file alone fits exactly. The active definitions still occupy
      // memory while a save is being checked.
      assert.equal(estimate(3_906_242), budget);
      files.add("large.figf", new Uint8Array(3_906_242).fill(32));
      assert.throws(() => session.replace(files), /E5007.*memory budget/);
      assert.equal(session.index(), accepted);
      add("../other.figf", "");
      assert.throws(() => session.replace(files), /E5007/);
      files.add("math.figf", Uint8Array.of(0xff));
      assert.throws(() => session.replace(files), /procedures\/math.figf:1:1: E1/);
      assert.equal(session.index(), accepted);
      assert.equal(session.replace(files), "[]");
      assert.equal(session.procedure_budget(), budget);
      add("math.figf", "");
      assert.throws(() => add("math.figf", ""), /E5007/);
      add("Math.figf", "");
      assert.throws(() => session.replace(files), /E5007/);
    } finally {
      files.free();
      session.free();
    }
    // The cells fit but there is no room left for the summary and notes.
    const compact = new TextEncoder().encode("x,y\n1,2\n");
    const limited = new module.CsvInput(compact.length, 2048);
    new Uint8Array(memory.buffer, limited.address(), compact.length).set(compact);
    assert.throws(() => limited.finish("compact.csv", 1n), /E5007:.*column summaries exceed/);
    const limitedStream = new module.CsvStream(compact.length, 2048);
    assert.equal(limitedStream.push(compact), true);
    assert.throws(() => limitedStream.finish("compact.csv", 1n), /E5007:.*column summaries exceed/);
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
      const hover = (overrides) => JSON.parse(samples.hover(paths, JSON.stringify({
        bounds: [0, 7200, 0, 1024], width: 200, height: 256, x: 100, y: 3,
        logX: false, logY: false, unified: false, ...overrides,
      })));
      const epoch = Date.UTC(2026, 2, 1, 1) / 1000;
      assert.deepEqual(hover(), [{
        series: 0, index: 1, x: epoch, y: 1011.9, px: 100, py: 256 - 1011.9 / 4,
      }]);
      assert.deepEqual(hover({ unified: true, x: 108 }).map(p => [p.series, p.index]), [[0, 1], [1, 1]]);
      assert.deepEqual(hover({ unified: true, x: 109 }), []);
      for (const malformed of [{ width: 0 }, { bounds: [1, 0, 2, 3] }, { x: null }, { logY: 1 }]) {
        assert.throws(() => hover(malformed), /E5007.*invalid hover query/);
      }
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
      const query = { bounds: [0, 1, 0, 1], width: 100, height: 100, x: 48, y: 100,
        logX: true, logY: true, unified: false };
      const [point] = JSON.parse(line.hover(paths, JSON.stringify(query)));
      assert.equal(point.index, 3);
      assert.deepEqual([point.x, point.y, point.py], [3, 1, 100]);
      assert.ok(Math.abs(point.px - Math.log10(3) * 100) < 1e-10);
      assert.deepEqual([...scaled(true, false)], [1, 2, 2, 0, 3, 1, 4, -2, 5, 3]);
      assert.deepEqual([...scaled(false, true)], [0, 4, 1, 2, NaN, NaN, 3, 1, NaN, NaN, 5, 3]);
      assert.deepEqual(scaled(false, false), line.points(paths, counts, 100));
    } finally {
      line.free();
    }
  }
}

assert.equal(memories.size, 3, "the three modules must have separate memories");
console.log("compute, render and language service wasm modules loaded");
