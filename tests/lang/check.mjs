// Run the real CLI first. It validates pairs, input directories and links.
// Pass original bytes to the same Rust checker on wasm, including invalid UTF-8.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, extname, join, resolve, sep } from "node:path";
import { pathToFileURL } from "node:url";
import { checkExamples } from "./examples.mjs";
import { checkGraphs } from "./graphs.mjs";

const root = join("tests", "lang");
const target = resolve(process.env.CARGO_TARGET_DIR || "target");
const native = execFileSync(join(target, "release", "figlab"), ["test", root], { encoding: "utf8" });
const dir = join(target, "conformance");
const wasm = await import(pathToFileURL(join(dir, "conformance_wasm.js")));
wasm.initSync({ module: readFileSync(join(dir, "conformance_wasm_bg.wasm")) });

function fixtures(dir) {
  const inputs = new wasm.Fixtures();
  if (!existsSync(dir)) return inputs;
  for (const source of readdirSync(dir, { withFileTypes: true })) {
    assert.ok(source.isDirectory(), "expected source directories under inputs");
    inputs.source(source.name);
    const folder = join(dir, source.name);
    for (const file of readdirSync(folder, { withFileTypes: true })) {
      assert.ok(file.isFile(), "expected regular files in each source");
      // Resolve only keys from the directory listing. A script never supplies a path.
      const path = join(folder, file.name);
      inputs.file(source.name, file.name, { read: () => readFileSync(path) });
    }
  }
  return inputs;
}

function check(path, expected) {
  const exports = wasm.check(path, readFileSync(path), expected, {
    fixtures: () => fixtures(join(dirname(path), "inputs")),
  });
  return JSON.parse(exports);
}

const scripts = readdirSync(root, { recursive: true, withFileTypes: true })
  .filter((entry) => entry.isFile() && [".figc", ".figf"].includes(extname(entry.name)))
  .filter((entry) => !entry.parentPath.split(sep).includes("inputs"))
  .map((entry) => join(entry.parentPath, entry.name))
  .sort();

assert.equal(native.trim(), scripts.length + " passed, 0 failed");
for (const path of scripts) {
  const pair = path.replace(/[.]fig[cf]$/, ".expected.json");
  try {
    check(path, readFileSync(pair));
  } catch (error) {
    throw new Error(pair + ": " + error, { cause: error });
  }
}

checkExamples(target, check);
checkGraphs(target, check);

// Neither parsing nor checking a document needs an execution host.
for (const mode of ["parse", "check"]) {
  wasm.check("sample.figc", Buffer.from('export g "unused.svg"\n'), Buffer.from(JSON.stringify({
    doc: "Do not export a figure", mode, errors: [],
  })), { fixtures: () => assert.fail("unexpected access to inputs/") });
}

// A missing file can be an expected script error. An unreadable fixture cannot.
const host = {
  fixtures() {
    const inputs = new wasm.Fixtures();
    inputs.file("raw", "unused.csv", { read: () => assert.fail("unreadable") });
    return inputs;
  },
};
function missing(file) {
  const script = Buffer.from(`source raw\nload "${file}" from=raw format=csv header=1\n`);
  const expected = Buffer.from(JSON.stringify({
    doc: "Missing file", mode: "run", outputs: [],
    errors: [{ code: "E5007", line: 2, column: 6 }],
  }));
  wasm.check("load.figc", script, expected, host);
}
missing("absent.csv");
assert.throws(() => missing("unused.csv"), /cannot read fixture raw\/unused[.]csv/);

// Matching the error and state alone must not hide a missing log result.
const log = JSON.parse(readFileSync(join(root, "expressions/log.expected.json"), "utf8"));
log.log.pop();
assert.throws(
  () => check(join(root, "expressions/log.figc"), Buffer.from(JSON.stringify(log))),
  /expression log differs at result 5/,
);

// A changed sample must fail even when the script writes the expected SVG.
const wrong = JSON.parse(readFileSync(join(root, "m2/figure.expected.json"), "utf8"));
wrong.arrays["root.signal"].values[0] = "nan";
assert.throws(
  () => check(join(root, "m2/figure.figc"), Buffer.from(JSON.stringify(wrong))),
  /root\.signal: values\[0\]/,
);
console.log(scripts.length + " language cases passed on native and wasm");
