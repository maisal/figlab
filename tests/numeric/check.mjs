// Compare the raw bytes. JSON cannot preserve NaN payloads or signed zero.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
const target = resolve(process.env.CARGO_TARGET_DIR || "target");
const wasm = await import(pathToFileURL(resolve(target, "numeric/fit_numeric_wasm.js")));

const native = execFileSync(resolve(target, "release/examples/fit_numeric"), {
  maxBuffer: 4 * 1024 * 1024,
});
wasm.initSync({ module: readFileSync(resolve(target, "numeric/fit_numeric_wasm_bg.wasm")) });
const actual = Buffer.concat([wasm.reference(), wasm.gaussian()]);
assert.equal(actual.length, native.length);
const mismatch = native.findIndex((v, i) => v !== actual[i]);
assert.equal(mismatch, -1, "native and wasm differ at byte " + mismatch);
console.log("NIST StRD and Gaussian, identical result bytes:", native.length);

// Report the timing without failing on slow or shared machines.
const times = [];
for (let i = 0; i < 7; i++) {
  const start = performance.now();
  wasm.gaussian();
  times.push(performance.now() - start);
}
times.sort((a, b) => a - b);
console.log("100,000-point Gaussian in wasm, median ms:", times[3].toFixed(1));
