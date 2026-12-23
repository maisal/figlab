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

const wrongCalendar = parse("graphs/fig1.json");
wrongCalendar.axes.xTimeOrigin = 1735775999;
assert.throws(
  () => open({ "graphs/fig1.json": json(wrongCalendar) }),
  /calendar axis/,
);

const reopened = open({});
try {
  // The first valid timestamp is 1700000000.125. Never truncate it.
  assert.throws(() => reopened.create_graph("when", false, false), /E4005/);
  const elapsed = JSON.parse(reopened.create_graph("when", false, true));
  assert.equal(elapsed.graph.axes.xTimeOrigin, undefined);
  assert.equal(elapsed.graph.axes.bottom.label, "when (elapsed s)");
  const folder = parse("graphs/fig1.json").traces[0].overlay;
  assert.equal(folder, "root.scan.result");
  const curve = reopened.fitOverlay(folder);
  assert.ok(curve instanceof Float64Array);
  assert.equal(curve.length, 2050);
  assert.deepEqual([...curve.slice(0, 2)], [0, 1]);
  assert.deepEqual([...curve.slice(-2)], [2, 5]);
  assert.throws(() => reopened.fitOverlay("root.scan.missing"), /E3001/);
} finally {
  reopened.free();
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
  const points = () => [...grouped.points(paths, new Uint32Array(1), 640)];
  const original = points();
  assert.equal(original.length, 6);

  // A command can name a column outside the current folder and plot it
  // under more than one ID. Stage hidden traces as well as visible ones.
  const graph = JSON.parse(
    readFileSync("tests/lang/graphs/bars.expected.json", "utf8"),
  ).graphs.find((g) => g.id === "grouped");
  graph.axes.bars.labels = ["c", "a", "b"];
  for (const trace of graph.traces) {
    trace.x = "root.scan.labels";
    trace.y = "root.scan.signal";
  }
  const prepare = () => grouped.prepare_graph_bars(JSON.stringify(graph));
  const tight = grouped.stored_bytes();
  assert.throws(
    () => grouped.prepare_graph_bars(JSON.stringify(graph), tight),
    /E5007.*memory budget/,
  );
  assert.throws(
    () =>
      grouped.prepare_bars(
        JSON.stringify({ x: "root.scan.energy", y: [], bars: "histogram", bins: 100000 }),
        tight + 635904,
      ),
    /E5007.*memory budget/,
  );
  const next = prepare();
  assert.deepEqual(next.operations(), []);
  assert.deepEqual(points(), original);
  grouped.set_bars(next);
  const ordered = [0, original[5], 1, original[1], 2, original[3]];
  assert.deepEqual(points(), ordered);
  const all = JSON.stringify(graph.traces.map((t) => [t.x, t.y]));
  assert.deepEqual(
    [...grouped.points(all, new Uint32Array(2), 640)],
    [...ordered, ...ordered],
  );
  graph.traces[1].y = "root.scan.missing";
  assert.throws(prepare, /expected a numeric bar column/);
  assert.deepEqual(points(), ordered);
} finally {
  grouped.free();
}
// Reopening after an input edit must refresh both the stored settings
// and the worker cache. Only publish the two together after success.
const changed = open({
  "data/scan/labels.json": json(["a", "a", "b"]),
});
try {
  const { graphs } = JSON.parse(
    readFileSync("tests/lang/graphs/bars.expected.json", "utf8"),
  );
  for (const [id, column, stale, current, expected] of [
    ["counts", "labels", { labels: ["a", "ghost"] }, { labels: ["a", "b"] }, [0, 2, 1, 1]],
    ["bins1", "energy", { width: 9 }, { width: 1 }, [0.5, 1, 1.5, 2]],
  ]) {
    const graph = graphs.find((g) => g.id === id);
    const path = "root.scan." + column;
    graph.traces[0].x = path;
    graph.traces[0].y = path;
    Object.assign(graph.axes.bars, stale);
    const pending = changed.prepare_graph_bars(JSON.stringify(graph));
    Object.assign(graph.axes.bars, current);
    assert.deepEqual(pending.operations().map((op) => JSON.parse(op)), [
      { kind: "createGraph", graph, replace: true },
    ]);
    assert.deepEqual(pending.operations(), []);
    changed.set_bars(pending);
    const paths = JSON.stringify([[path, path]]);
    assert.deepEqual(
      [...changed.points(paths, new Uint32Array(1), 640)],
      expected,
    );
  }
} finally {
  changed.free();
}
console.log("Project paths, bar lengths and fit budgets passed");
