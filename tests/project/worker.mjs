// Test the optional codec with valid projects that are not rectangular tables.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { initSync, Samples } from "../../web/wasm/projects.js";

initSync({ module: readFileSync("web/wasm/projects_bg.wasm") });
const exe =
  process.platform === "win32" ? "project_native.exe" : "project_native";
const fixture = JSON.parse(
  execFileSync(
    join(process.env.CARGO_TARGET_DIR || "target", "release/examples", exe),
  ),
);
const parse = (path) => JSON.parse(Buffer.from(fixture[path]));
const json = (data) => Buffer.from(JSON.stringify(data));

function open(changes) {
  const data = { ...fixture, ...changes };
  return Samples.open_project(
    {
      size: (path) => data[path].length,
      readAt(path, start, bytes) {
        const slice = data[path].slice(start, start + bytes.length);
        bytes.set(slice);
        return slice.length;
      },
    },
    "fixture",
    2_000_000_000,
  );
}

const root = parse("data/_folder.json");
root.children.push({ kind: "array", name: "when", text: false });
const mixed = open({
  "data/_folder.json": json(root),
  "data/when.json": fixture["data/scan/energy.json"],
  "data/when.npy": fixture["data/scan/energy.npy"],
});
try {
  const paths = JSON.stringify([["root.when", "root.scan.signal"]]);
  const pairs = mixed.points(paths, new Uint32Array(1), 640);
  assert.deepEqual([...pairs.filter((_, i) => i % 2 === 0)], [0, 1, 2]);
  assert.throws(
    () =>
      mixed.quick_fit(
        JSON.stringify({
          x: "energy",
          y: "signal",
          model: "line",
          range: [0, 2],
        }),
        21504,
      ),
    /E5014/,
  );
} finally {
  mixed.free();
}

const ragged = open({
  "data/scan/labels.meta.json": json({
    ...parse("data/scan/labels.meta.json"),
    shape: [4],
  }),
  "data/scan/labels.json": json(["a", "b", "c", "d"]),
});
try {
  assert.ok(
    !JSON.parse(ragged.summary()).columns.some((c) => c.name === "labels"),
  );
  assert.throws(
    () =>
      ragged.prepare_bars(
        JSON.stringify({
          x: "labels",
          y: ["signal"],
          bars: "group",
        }),
      ),
    /same length/,
  );
} finally {
  ragged.free();
}

const grouped = open({
  "manifest.json": json({ ...parse("manifest.json"), current: "root" }),
  "data/scan/labels.json": json(["a", "b", "c"]),
});
try {
  grouped.set_bars(
    grouped.prepare_bars(
      JSON.stringify({
        x: "root.scan.labels",
        y: ["root.scan.signal"],
        bars: "group",
        restore: true,
      }),
    ),
  );
  const paths = JSON.stringify([["root.scan.labels", "root.scan.signal"]]);
  assert.equal(grouped.points(paths, new Uint32Array(1), 640).length, 6);
} finally {
  grouped.free();
}
console.log("Project paths, bar lengths and fit budgets passed");
