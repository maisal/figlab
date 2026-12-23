// Compare fresh exports from the CLI with the wasm command runner.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";

// Only these scripts run with disk access. All input and output paths come
// from this list or the fixed time fixture, never from an export message.
const cases = [
  ["view", ["both.svg", "single.svg", "reset.svg", "removed.svg"]],
  ["fit-overlay", ["base.svg", "first.svg", "second.svg", "hidden.svg", "cleared.svg"]],
  ["fit-failed", ["before.svg"]],
  ["fit-time", ["calendar.svg", "elapsed.svg"]],
  ["time", ["calendar.svg", "elapsed.svg"]],
  ["curve", ["curve.svg"]],
  ["bars", ["grouped.svg", "hidden.svg", "stacked.svg", "counts.svg", "bins.svg"]],
  ["multiline", ["labels.svg"]],
];

function compare(name, native, wasm) {
  assert.ok(native.equals(Buffer.from(wasm)), name + " differs between native and wasm");
}

function checkOverlay(name, svg, exports) {
  const paths = [...svg.matchAll(/<path class="trace"[^>]* d="([^"]+)"/g)];
  if (name === "hidden.svg") {
    assert.equal(paths.length, 0);
    return;
  }
  if (name === "base.svg" || name === "cleared.svg") {
    assert.equal(paths.length, 1);
    assert.equal(svg, exports[0][1]);
    return;
  }
  assert.equal(paths.length, 2);
  assert.match(paths[1][0], /stroke="#be3050"/);
  const points = ([, d]) => d.slice(1).split(" L").map((point) => point.split(" ").map(Number));
  const [data, curve] = paths.map(points);
  assert.equal(curve.length, 1025);
  const close = (a, b) => assert.ok(Math.abs(a - b) < 1e-8, name + " had a misplaced fit sample");
  const byTime = name === "calendar.svg" || name === "elapsed.svg";
  const first = name === "second.svg" ? 1 : 0;
  const last = byTime ? 4 : first + 3;
  // Match endpoints to the measured coordinates on each plot. Calendar
  // labels change the left margin, so raw SVG positions can differ.
  for (const axis of [0, 1]) {
    close(curve[0][axis], data[first][axis]);
    close(curve[1024][axis], data[last][axis]);
    close(curve[512][axis], byTime ? data[2][axis] : (data[first][axis] + data[last][axis]) / 2);
  }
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
      if (id === "time" || id === "fit-time") {
        mkdirSync(join(project, "raw"));
        copyFileSync(join(dir, "inputs/raw/times.csv"), join(project, "raw/times.csv"));
      }
      const run = () => execFileSync(join(target, "release", "figlab"),
        ["run", script, "--project", project], { stdio: "pipe" });
      if (id === "fit-failed") {
        assert.throws(run, (e) => e.status !== 0 && /:10:1: E5014/.test(e.stderr.toString()));
      } else {
        run();
      }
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
        if (id.startsWith("fit-")) checkOverlay(name, svg, exports);
        count++;
      }
    } finally {
      rmSync(project, { recursive: true, force: true });
    }
  }
  console.log(count + " SVG exports matched byte for byte on native and wasm");
}
