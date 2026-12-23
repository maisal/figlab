// Compare every file from the same Rust fixture on native and wasm.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const target = resolve(process.env.CARGO_TARGET_DIR || "target");
const exe = process.platform === "win32" ? "project_native.exe" : "project_native";
const native = execFileSync(join(target, "release/examples", exe), { encoding: "utf8" });
const dir = join(target, "project");
const module = await import(pathToFileURL(join(dir, "project_wasm.js")));
module.initSync({ module: readFileSync(join(dir, "project_wasm_bg.wasm")) });
const bytes = JSON.parse(native);
assert.deepEqual(JSON.parse(module.round_trip()), bytes);
assert.equal(JSON.parse(Buffer.from(bytes["manifest.json"])).formatVersion, 1);
assert.deepEqual(JSON.parse(Buffer.from(bytes["data/scan/labels.json"])), [null, "", "B\nC"]);
const grid = Buffer.from(bytes["data/scan/grid.npy"]);
assert.equal(grid.readBigUInt64LE(grid.length - 16), 9007199254740993n);
assert.equal(grid.readBigUInt64LE(grid.length - 8), 18446744073709551615n);
console.log(Object.keys(bytes).length + " project files match on native and wasm");
