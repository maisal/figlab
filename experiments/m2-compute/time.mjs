// Compare two complete wasm results byte for byte before timing the same calls.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { gzipSync } from "node:zlib";

const warmup = 6;
const repeats = 30;
const levels = ["z", "3"];
const reverse = [...levels].reverse();
const sizes = {};
const modules = {};

console.log({ node: process.version, v8: process.versions.v8, warmup, repeats });
for (const level of levels) {
  const dir = new URL(`./pkg/${level}/`, import.meta.url);
  const bench = await import(new URL("bench.js", dir));
  for (const name of ["bench", "compute"]) {
    const bytes = readFileSync(new URL(`${name}_bg.wasm`, dir));
    sizes[`${name} ${level}`] = {
      bytes: bytes.length,
      gzip9: gzipSync(bytes, { level: 9 }).length,
    };
    if (name === "bench") {
      await bench.default({ module_or_path: bytes });
    }
  }
  modules[level] = {
    gaussian: new bench.Gaussian(100_000),
    line: new bench.Line(10_000_000),
  };
}
console.table(sizes);

const workloads = {
  gauss: ({ gaussian }) => gaussian.fit(),
  rebuild: ({ line }) => line.rebuild(),
  full: ({ line }) => line.select(0, 9_999_999),
  zoom: ({ line }) => line.select(4_950_000, 5_049_999),
};

function bytes(array) {
  return Buffer.from(array.buffer, array.byteOffset, array.byteLength);
}

const reference = {};
for (const [name, run] of Object.entries(workloads)) {
  const result = run(modules.z);
  assert.ok(result instanceof Float64Array);
  if (name === "gauss") {
    assert.equal(result.length, 29);
    assert.ok(result.every(Number.isFinite));
    assert.equal(result[25], 99_996);
    console.log("parameters", result.slice(0, 4), "RSS and counts", result.slice(24));
  } else {
    assert.equal(result.length % 2, 0);
    assert.ok(result.length >= 2 * 3200);
    assert.ok(result.includes(5) && result.includes(NaN));
    console.log(name, result.length / 2, "xy pairs including gaps");
  }
  reference[name] = bytes(result);
  assert.ok(reference[name].equals(bytes(run(modules[3]))), `${name} differs between builds`);
}
assert.ok(reference.rebuild.equals(reference.full));
console.log("All outputs match byte for byte.");

const results = {};
for (const [name, run] of Object.entries(workloads)) {
  const times = { z: [], 3: [] };
  for (let i = -warmup; i < repeats; ++i) {
    // Alternate the first build to reduce bias from changes in system load.
    for (const level of i % 2 ? reverse : levels) {
      const start = performance.now();
      const result = run(modules[level]);
      const elapsed = performance.now() - start;
      assert.ok(bytes(result).equals(reference[name]), `${name} ${level} changed`);
      if (i >= 0) times[level].push(elapsed);
    }
  }
  for (const level of levels) {
    const sorted = times[level].sort((a, b) => a - b);
    const median = (sorted[repeats / 2 - 1] + sorted[repeats / 2]) / 2;
    const p95 = sorted[Math.ceil(0.95 * repeats) - 1];
    results[`${name} ${level}`] = { median, p95 };
  }
}
console.table(results);
