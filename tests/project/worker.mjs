// Test the optional codec with valid projects that are not rectangular tables.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { initSync, Samples, FunctionFiles } from "../../web/wasm/projects.js";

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

// Read only the requested rows. A late conversion error must leave the
// earlier assignments, the matrix and the current plot untouched.
const edits = open({});
try {
  const grid = "root.scan.grid";
  const signal = "root.scan.signal";
  const columns = JSON.stringify([
    { path: signal },
    { path: grid, index: 1 },
    { path: grid, index: 2 },
    { path: grid, coordinate: true },
  ]);
  const cells = () => JSON.parse(new TextDecoder().decode(edits.table_cells(columns, 0, 3)));
  const before = cells();
  assert.deepEqual(before, [
    [1, -0, 3], ["1", "9007199254740993"], ["2", "18446744073709551615"],
    [0.125, -0.25],
  ]);
  const info = JSON.parse(edits.table_arrays()).find((a) => a.path === grid);
  assert.equal(info.width, 3);
  assert.equal(info.count, 2);
  assert.equal(info.integer, true);
  assert.throws(() => edits.table_cells(columns, 0, 257), /Invalid table range/);
  assert.throws(() => edits.table_edit("signal[0] = 9\ngrid[2, 0] = -1"), /E5005/);
  assert.deepEqual(cells(), before);
  assert.throws(() => edits.table_edit("signal[0] = 9\nenergy[0] = 100"), /ascending X/);
  assert.deepEqual(cells(), before);
  const result = edits.table_edit(
    'root.scan.signal[0..1] = [8, -0]\ngrid[1, 0..1] = [6, 7]\n' +
    'labels[0..2] = textcells(["", "\\N", "a\\nb"])\narray root.more = [5]\n',
  );
  assert.equal(JSON.parse(result).changed, true);
  assert.deepEqual(cells(), [[8, -0, 3], ["6", "7"], before[2], before[3]]);
  const extra = JSON.stringify([{ path: "root.more" }, { path: "root.scan.labels" }]);
  assert.deepEqual(JSON.parse(new TextDecoder().decode(edits.table_cells(extra, 0, 4))),
    [[5], ["", null, "a\nb"]]);
  assert.equal(JSON.parse(edits.table_arrays(true)).find((a) => a.path === signal).max, 8);
} finally {
  edits.free();
}

const bars = open({});
try {
  const { graphs } = JSON.parse(
    readFileSync("tests/lang/graphs/bars.expected.json", "utf8"),
  );
  const graph = graphs.find((g) => g.id === "counts");
  graph.traces[0].x = graph.traces[0].y = "root.scan.labels";
  graph.axes.bars.labels = ["a", "b", "c"];
  const action = JSON.parse(bars.table_edit(
    'labels[0..2] = ["Q", "R", "Q"]',
    JSON.stringify(graph),
  ));
  assert.deepEqual(action.operation.graph.axes.bars.labels, ["Q", "R"]);
  const values = () => [...bars.points(
    JSON.stringify([["root.scan.labels", "root.scan.labels"]]),
    new Uint32Array(1),
    640,
  )];
  assert.deepEqual(values(), [0, 2, 1, 1]);
  assert.throws(() => bars.table_edit(
    'labels[0] = "broken"\nlabels[3] = "missing"',
    JSON.stringify(action.operation.graph),
  ), /E5001/);
  assert.deepEqual(values(), [0, 2, 1, 1]);
  // Saving the chart and then switching panels must keep the same guard.
  const saved = bars.stage_project(
    { begin: () => true, append: () => {} }, 1n, 1n, JSON.stringify(action.operation.graph),
  );
  bars.accept_save(saved);
  assert.throws(() => bars.table_edit(
    String.raw`labels[0..2] = textcells(["\N", "\N", "\N"])`,
  ), /E4005/);
  assert.deepEqual(values(), [0, 2, 1, 1]);
} finally {
  bars.free();
}
console.log("Table windows and atomic edits passed");

const guarded = Samples.blank();
try {
  assert.throws(() => guarded.table_edit("array root.ok = [1]\narray root.cOm1 = [2]"), /E5007/);
  assert.deepEqual(guarded.root_paths(), []);
  assert.throws(() => guarded.table_edit("array root.ok = [1]", undefined, 128), /E5007/);
  const files = new FunctionFiles();
  files.add("long.figf", Buffer.from("//" + "p".repeat(3906232) + "\n"));
  guarded.use_procedures(files);
  assert.throws(() => guarded.table_edit('array root.note1 = ["' + "q".repeat(5000) + '"]'), /E5007/);
  assert.deepEqual(guarded.root_paths(), []);
} finally {
  guarded.free();
}

// Checkpoint handles never cross to the page. Swapping the same handle
// back restores the edited state without rereading any input.
const history = open({});
try {
  const graph = parse("graphs/fig1.json");
  const paths = JSON.stringify([["root.scan.energy", "root.scan.signal"]]);
  const points = () => [...history.points(paths, new Uint32Array(1), 640)];
  const original = points();
  const before = history.undo_bytes();
  assert.ok(before > 0);
  assert.ok(history.fit_reserve("root.scan.signal") > 256 * 1024);
  assert.equal(history.fit_reserve("root.missing"), 100_000_000);
  assert.equal(history.checkpoint(before - 1), undefined);
  const entry = history.checkpoint(before);
  try {
    history.table_edit('signal[0] = 9\ngrid[2, 1] = 6\narray root.newData = [1]');
    history.command("cd root");
    history.finish_import(history.start_import("source extra", 0));
    history.use_procedures(new FunctionFiles());
    const edited = points();
    assert.equal(edited[1], 9);
    const restore = (target, budget = 2_000_000_000) =>
      history.restore_checkpoint(entry, JSON.stringify(target), budget);
    const broken = structuredClone(graph);
    broken.traces[0].y = "root.newData";
    assert.throws(() => restore(broken), /E3001/);
    assert.throws(() => restore(graph, 0), /E5007/);
    assert.deepEqual(points(), edited);
    assert.deepEqual(history.source_names(), ["extra", "raw"]);
    assert.equal(JSON.parse(history.editor_index()).folder, "root");
    restore(graph);
    assert.deepEqual(points(), original);
    assert.deepEqual(history.source_names(), ["raw"]);
    assert.equal(JSON.parse(history.editor_index()).folder, "root.scan");
    assert.ok(!history.root_paths().includes("root.newData"));
    const matrix = () => JSON.parse(new TextDecoder().decode(history.table_cells(
      JSON.stringify([{path:"root.scan.grid",index:2}]), 1, 1,
    )));
    assert.deepEqual(matrix(), [["18446744073709551615"]]);
    assert.deepEqual(JSON.parse(history.procedure_text()), {});
    restore(undefined);
    assert.deepEqual(points(), edited);
    assert.deepEqual(matrix(), [["6"]]);
    assert.deepEqual(history.source_names(), ["extra", "raw"]);
    assert.ok(history.root_paths().includes("root.newData"));
  } finally {
    entry.free();
  }
} finally {
  history.free();
}

const chart = open({"data/scan/labels.json":json(["a","a","b"])});
try {
  const graph = JSON.parse(
    readFileSync("tests/lang/graphs/bars.expected.json", "utf8"),
  ).graphs.find((g) => g.id === "counts");
  const path = "root.scan.labels";
  graph.traces[0].x = graph.traces[0].y = path;
  graph.axes.bars.labels = ["a", "b"];
  chart.set_bars(chart.prepare_graph_bars(JSON.stringify(graph)));
  const points = () => [...chart.points(
    JSON.stringify([[path, path]]), new Uint32Array(1), 640,
  )];
  const entry = chart.checkpoint(100_000_000);
  try {
    chart.table_edit('labels[0..2] = ["a", "b", "b"]', JSON.stringify(graph));
    const restore = (target) =>
      chart.restore_checkpoint(entry, JSON.stringify(target), 2_000_000_000);
    const broken = structuredClone(graph);
    broken.traces[0].x = broken.traces[0].y = "root.scan.missing";
    assert.throws(() => restore(broken), /E3001|E400[45]|E5007/);
    assert.deepEqual(points(), [0, 1, 1, 2]);
    restore(graph);
    assert.deepEqual(points(), [0, 2, 1, 1]);
    restore(graph);
    assert.deepEqual(points(), [0, 1, 1, 2]);
  } finally {
    entry.free();
  }
} finally {
  chart.free();
}

// A save changes the disk baseline, not the history prefix from open.
// An undo can remove the last active graph and the entire editable suffix.
const written = open({});
try {
  const original = written.history("");
  function save(commands, remove) {
    const files = new Map();
    let data;
    const staged = written.stage_project({
      begin(path) { files.set(path, data = []); return true; },
      append(chunk) { data.push(Buffer.from(chunk)); },
    }, 2n, 1n, undefined, commands, false, remove);
    written.accept_save(staged, true);
    assert.equal(written.history(""), original);
    assert.equal(Buffer.concat(files.get("history.figc")).toString(), original + commands);
    return JSON.parse(Buffer.concat(files.get("manifest.json"))).graphs;
  }
  assert.deepEqual(save("let a = 1\n"), ["fig1"]);
  assert.deepEqual(save("let a = 1\nlet b = 2\n"), ["fig1"]);
  assert.deepEqual(save("", "fig1"), []);
} finally {
  written.free();
}

const reserved = Samples.blank();
try {
  assert.throws(() => reserved.command(
    "array x = zeros(2048)", undefined, 2_000_000_000 - 4096,
  ), /E5011|E5007/);
  assert.deepEqual(reserved.root_paths(), []);
  reserved.command("array x = zeros(2048)");
  assert.deepEqual(reserved.root_paths(), ["root.x"]);
} finally {
  reserved.free();
}
console.log("Undo checkpoints, restored caches and saved history passed");
