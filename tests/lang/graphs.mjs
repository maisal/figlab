// Compare fresh exports from the CLI with the wasm command runner.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";

// Only these scripts run with disk access. All input and output paths come
// from this list or the fixed time fixture, never from an export message.
const cases = [
  ["view", ["both.svg", "single.svg", "reset.svg", "removed.svg"]],
  ["time", ["calendar.svg", "elapsed.svg"]],
  ["curve", ["curve.svg"]],
  ["bars", ["grouped.svg", "hidden.svg", "stacked.svg", "counts.svg", "bins.svg"]],
  ["multiline", ["labels.svg"]],
];

function compare(name, native, wasm) {
  assert.ok(native.equals(Buffer.from(wasm)), name + " differs between native and wasm");
}

export function checkGraphs(target, check) {
  const dir = join("tests", "lang", "graphs");
  let count = 0;
  for (const [id, names] of cases) {
    const script = join(dir, id + ".figc");
    const expected = readFileSync(join(dir, id + ".expected.json"));
    const exports = check(script, expected);
    if (id === "bars") {
      const wrong = JSON.parse(expected);
      wrong.graphs[0].traces[0].id = "otherName";
      assert.throws(() => check(script, Buffer.from(JSON.stringify(wrong))), /graph model differs/);
    }
    assert.deepEqual(exports.map(([name]) => name), names, script + " export order");

    const project = mkdtempSync(join(target, "graph-"));
    try {
      if (id === "time") {
        mkdirSync(join(project, "raw"));
        copyFileSync(join(dir, "inputs/raw/times.csv"), join(project, "raw/times.csv"));
      }
      execFileSync(join(target, "release", "figlab"), ["run", script, "--project", project]);
      for (const [i, name] of names.entries()) {
        const native = readFileSync(join(project, name));
        const svg = exports[i][1];
        compare(name, native, svg);
        if (id === "bars" || id === "multiline") {
          const bars = id === "bars" ? [8, 3, 8, 3, 2] : [4];
          assert.equal(svg.match(/class="trace"/g)?.length, bars[i], name);
        }
        if (id === "curve") {
          const traces = [...svg.matchAll(/<path class="trace"[^>]* d="([^"]+)"/g)];
          assert.equal(traces.length, 1);
          const ys = traces[0][1].split(" L").map((point) => Number(point.split(" ")[1]));
          assert.equal(ys.length, 5);
          // The fitted line rises by three at every point. The observed
          // series jumps from 11 to 20 at the excluded last point.
          const step = ys[1] - ys[0];
          assert.ok(step < -1e-8, "expected a rising fit");
          for (let j = 2; j < ys.length; ++j)
            assert.ok(Math.abs(ys[j] - ys[j - 1] - step) < 1e-8, "expected a straight fit");
          // An unchanged file name cannot hide a single changed byte.
          const changed = Buffer.from(native);
          changed[0] ^= 1;
          assert.throws(() => compare(name, changed, svg), /differs between native and wasm/);
        }
        count++;
      }
    } finally {
      rmSync(project, { recursive: true, force: true });
    }
  }
  console.log(count + " SVG exports matched byte for byte on native and wasm");
}
