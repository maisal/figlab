import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { checkSamples, compareReference, prepareResults } from "./figures.mjs";

const path = "tests/figures/m2/expected.svg";
const approved = readFileSync(path, "utf8");

test("remove stale hashes and diffs before a rerun", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "figlab-rerun-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const names = ["hashes.json", "figure.diff"];
  for (const name of names) writeFileSync(join(dir, name), "old");
  prepareResults(dir);
  for (const name of names) {
    assert.throws(() => readFileSync(join(dir, name)), { code: "ENOENT" });
  }
});

for (const [name, changed] of [
  ["point", approved.replace(/(class="trace"[^>]* d="M)[^ ]+/, "$1-1")],
  ["label", approved.replace(">signal</text>", ">changed</text>")],
]) {
  test(`reject a changed ${name} and keep the approved SVG intact`, (t) => {
    const dir = mkdtempSync(join(tmpdir(), "figlab-reference-"));
    t.after(() => rmSync(dir, { recursive: true, force: true }));
    writeFileSync(join(dir, "figure.svg"), changed);
    assert.throws(() => compareReference(dir), /SVG differs/);
    assert.match(readFileSync(join(dir, "figure.diff"), "utf8"), /^-<(path|text) /m);
    assert.equal(readFileSync(path, "utf8"), approved);
  });
}

test("reject a changed numeric result even with an unchanged SVG", () => {
  const data = readFileSync("tests/import/utf8_bom.csv");
  const numbers = data.toString().trim().split(/\r?\n/).slice(1).flatMap((row) => row.split(",").map(Number));
  const points = Buffer.from(new Float64Array(numbers).buffer);
  checkSamples("figure", data, points, approved);
  points[16 * 15 + 8] ^= 1;
  assert.throws(() => checkSamples("figure", data, points, approved), /sample 15/);
});
