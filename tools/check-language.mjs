// Use the production loaders and the same worker host as check-worker.mjs.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { Worker } from "node:worker_threads";

export async function checkLanguage(t, dist, host) {
  globalThis.document = { baseURI: dist.href };
  const manifest = JSON.parse(
    await readFile(new URL(".vite/manifest.json", dist)),
  );
  const load = (entry) => import(new URL(manifest[entry].file, dist));
  const { createLanguageBridge } = await load("src/language-bridge.ts");
  const { createPlotBridge } = await load("src/bridge.ts");

  // Keep a real fit pending until completion succeeds. Do not depend on how
  // many milliseconds the solver takes on a particular test machine.
  const started = Promise.withResolvers();
  const release = Promise.withResolvers();
  const threads = [];
  globalThis.Worker = class {
    constructor(url, options) {
      assert.equal(options.type, "module");
      this.thread = new Worker(new URL(host), { workerData: url.href });
      threads.push(this);
      this.thread.on("error", (error) => this.onerror(error));
      this.thread.on("message", async (data) => {
        if (data.kind === "fit") await release.promise;
        this.onmessage({ data });
      });
    }
    postMessage(data) {
      if (data.kind === "index" && data.index) {
        for (const entry of data.index.entries)
          assert.ok(!("samples" in entry));
        for (const names of [
          data.index.sources ?? [],
          ...Object.values(data.index.graphs ?? {}),
        ])
          assert.ok(!("samples" in names));
      }
      if (data.kind === "inspect") this.last = data;
      this.thread.postMessage({
        data,
        name: data.file?.name,
        lastModified: data.file?.lastModified,
      });
      if (data.kind === "fit") started.resolve();
    }
    terminate() {
      void this.thread.terminate();
    }
  };
  const language = createLanguageBridge();
  t.after(() => language.dispose());
  const plot = await createPlotBridge();
  t.after(() => plot.dispose());
  assert.equal(threads.length, 2);
  const [worker] = threads;

  const failedOpen = assert.rejects(plot.open(new File([], "empty.csv")), /E5007/);
  const functions = await plot.replaceFunctions([
    new File(
      [
        "/// Linear transform\n/// alpha: gain\n" +
          "fn custom(x | alpha, beta) = ordinary(x) * alpha + beta",
      ],
      "curves.figf",
    ),
    new File(["fn ordinary(x) = x"], "helpers.figf"),
  ]);
  await failedOpen;
  assert.deepEqual(functions.map((f) => f.path), ["custom", "ordinary"]);
  assert.deepEqual(functions[0].inputs, ["x"]);
  assert.deepEqual(functions[0].params, ["alpha", "beta"]);
  assert.equal(
    functions[0].help,
    "fn custom(x | alpha, beta)\nLinear transform\n  alpha  gain\n",
  );
  await assert.rejects(
    plot.replaceFunctions([new File(["fn custom(x) = y"], "curves.figf")]),
    /procedures\/curves.figf:1:16: E3012/,
  );
  // These descriptors have no arrayBuffer. Any read before rejecting the
  // whole batch would fail with a TypeError instead of the budget error.
  for (const sizes of [
    [3_906_243],
    [1_953_120, 1_953_120],
    [2 ** 32],
    [-1],
    [NaN],
  ]) {
    const files = sizes.map((size, i) => ({ name: i + ".figf", size }));
    await assert.rejects(plot.replaceFunctions(files), /E5007.*memory budget/);
  }
  const { columns } = await plot.open(
    new File(["x,y\n0,1\n1,2\n2,5\n3,7\n"], "fit.csv"),
  );
  const vector = (path) => ({
    kind: "array",
    path,
    type: "float64",
    shape: [4],
    coordinates: [false],
  });
  const index = {
    folder: "root",
    entries: [
      ...columns.map((c) => ({
        ...vector("root." + c.name),
        type: c.name === "x" ? "int64" : "uint64",
        samples: new Float64Array(4),
      })),
      { kind: "variable", path: "root.v", type: "number" },
      { ...vector("root.matrix"), shape: [2, 2], coordinates: [true, false] },
      { kind: "folder", path: "root.scans" },
      { kind: "folder", path: "root.scans.run" },
      vector("root.scans.run.signal"),
      ...functions,
    ],
  };
  assert.equal(language.replaceIndex(1, index), true);
  const query = (source, kind = "figc") => {
    const lines = source.replace(/^\uFEFF/, "").split("\n");
    return {
      kind,
      source,
      cursor: { line: lines.length, column: [...lines.at(-1)].length + 1 },
    };
  };
  const labels = async (...args) =>
    (await language.inspect(query(...args))).completion.items.map(
      (i) => i.label,
    );
  const fit = plot.fit(
    { x: "x", y: "y", model: "line", range: [0, 3] },
    new AbortController().signal,
  );
  await started.promise;
  const interrupted = assert.rejects(language.inspect(query("plot g m")), {
    name: "AbortError",
  });
  assert.deepEqual(await labels("plot g "), ["x", "y", "scans"]);
  await interrupted;
  release.resolve();
  assert.equal((await fit).npts, 4);
  assert.deepEqual(await labels("pl"), ["plot"]);
  assert.deepEqual(await labels("image g "), ["matrix", "scans"]);
  assert.deepEqual(await labels("axis g "), [
    "left",
    "right",
    "bottom",
    "top",
    "both",
  ]);
  assert.deepEqual(await labels("axis g bottom time=ca"), ["calendar"]);
  assert.deepEqual(await labels("axis g bottom scale=log time="), ["elapsed"]);
  assert.deepEqual(await labels("axis g bottom time=calendar scale="), ["linear"]);
  assert.deepEqual(await labels("axis g left time="), []);
  assert.deepEqual(await labels("axis g both xscale=linear "), [
    "yscale", "xlimits", "ylimits", "hidden",
  ]);
  const left = await labels("axis g left ");
  assert.ok(left.includes("scale") && !left.includes("xscale") && !left.includes("time"));
  assert.ok((await labels("axis g bottom ")).includes("time"));
  assert.deepEqual(await labels("plot g y style=bars barmode=hi"), [
    "histogram",
  ]);
  assert.deepEqual(await labels("plot g y style=bars barmode="), [
    "count", "histogram",
  ]);
  assert.deepEqual(await labels("plot g y vs x style=bars barmode="), [
    "group", "stack",
  ]);
  assert.ok(!(await labels("plot g y vs x style=bars ")).includes("bins"));
  assert.ok(!(await labels("style g signal[1] ")).includes("overlay"));
  assert.ok((await labels("style g signal ")).includes("overlay"));
  assert.deepEqual(await labels("plot g y style=ma"), ["markers"]);
  assert.deepEqual(await labels("graph g height=5m"), ["mm"]);
  assert.deepEqual(await labels("plot g y vs root.scans.run."), ["signal"]);
  assert.deepEqual(
    await labels("for d in folders(root.scans) do\n    plot g d."),
    ["signal"],
  );
  assert.deepEqual(await labels("fit y model=line init=(a=1, "), ["b"]);
  assert.deepEqual(await labels("fit y model=custom fix=["), ["alpha", "beta"]);
  const models = await labels("fit y model=");
  assert.ok(
    models.includes("gauss") &&
      models.includes("custom") &&
      !models.includes("ordinary"),
  );
  const options = await labels("plot g y style=markers\r\n    ");
  assert.ok(options.includes("color") && !options.includes("style"));
  assert.ok(!options.includes("barmode") && !options.includes("bins"));
  assert.ok((await labels("plot g y style=bars barmode=histogram ")).includes("bins"));
  assert.ok(!(await labels("plot g y style=bars barmode=count ")).includes("bins"));
  assert.ok((await labels("array a = ")).includes("ordinary"));
  const body = await labels("fn f(n) = ", "figf");
  assert.ok(body.includes("n") && !body.includes("matrix"));
  assert.equal(
    (await language.inspect(query("plot g y // style="))).completion,
    undefined,
  );
  assert.equal(
    (await language.inspect(query('plot g y label="plot'))).completion,
    undefined,
  );
  const hover = (source, column) =>
    language
      .inspect({ kind: "figc", source, cursor: { line: 1, column } })
      .then((r) => r.hover);
  assert.deepEqual((await hover("custom(x, 1, 2)", 2)).entry, functions[0]);
  assert.deepEqual((await hover("help custom", 7)).entry, functions[0]);
  const replacement = await language.inspect({
    kind: "figc",
    source: "plot g y style=line",
    cursor: { line: 1, column: 16 },
  });
  assert.equal(replacement.completion.from, 16);
  assert.equal(replacement.completion.to, 20);
  const key = await language.inspect({
    kind: "figc",
    source: "plot g y style=line size=1mm",
    cursor: { line: 1, column: 11 },
  });
  assert.deepEqual(key.completion.items.map((i) => i.label), ["style"]);
  assert.equal(key.completion.from, 10);
  assert.equal(key.completion.to, 15);
  assert.equal(
    (await hover("fit y model=line init=(a=1)", 24)).kind,
    "parameter",
  );
  const model = await hover("fit y model=gauss", 14);
  assert.ok(
    model.topic.params.length && model.topic.body && model.topic.params[0].unit,
  );
  assert.ok(
    (await hover("plot g y style=line", 11)).field.values.includes("line"),
  );
  assert.deepEqual((await hover("matrix + 1", 2)).entry.coordinates, [
    true,
    false,
  ]);
  // The native checker reads these cases with the same project metadata.
  const fixture = new URL(
    "../crates/figlab-lang/tests/fixtures/semantic.json",
    import.meta.url,
  );
  for (const { kind, source, errors } of JSON.parse(await readFile(fixture))) {
    const checked = await language.inspect({ kind, source });
    assert.deepEqual(
      checked.diagnostics.map((d) => [d.code, d.line, d.column]),
      errors,
      source,
    );
  }
  const result = await language.inspect(
    query('\uFEFFplot g y label="🚀" style=bad\r\nlet a ='),
  );
  assert.deepEqual(
    result.diagnostics.map((d) => [d.line, d.column, d.code]),
    [
      [1, 26, "E4005"],
      [2, 8, "E2001"],
    ],
  );
  assert.equal(result.tokens.find((t) => t.text === "style").role, "option");

  assert.equal(
    language.replaceIndex(2, {
      ...index,
      entries: [
        ...index.entries,
        vector("root.b"),
        vector("root.line"),
        vector("root.blue"),
      ],
    }),
    true,
  );

  // Array names can occur inside nested calls in fit records. They do not
  // bind parameters, even when a model uses the same spelling.
  const hoverName = (source, word) =>
    hover(source, source.lastIndexOf(word) + 1);
  for (const option of ["init", "bounds"]) {
    const start = "fit y model=line " + option + "=(a=";
    const expression = start + "max(b)";
    assert.deepEqual(await labels(expression + ", "), ["b"]);
    assert.equal((await hoverName(expression, "b")).entry.path, "root.b");
    assert.ok((await labels(start)).includes("x"));
    assert.ok((await labels(start + "max(")).includes("x"));
    assert.ok((await labels(start + "fill(2, ")).includes("x"));
  }
  assert.deepEqual(await labels("plot g y yerr=sq"), ["sqrt"]);
  assert.deepEqual(await labels("fit y sigma=cus"), ["custom"]);
  assert.deepEqual(await labels("plot g sq"), []);
  assert.deepEqual(await labels("plot g y vs sq"), []);
  assert.deepEqual(await labels("plot g matrix"), []);
  assert.deepEqual(await labels("image g matrix"), ["matrix"]);

  const range = "fit y model=line points=10.. ";
  const ends = await labels(range);
  assert.ok(
    ends.includes("into") &&
      ends.includes("x") &&
      !ends.includes("model") &&
      !ends.includes("points"),
  );
  assert.ok((await labels(range + "in")).includes("into"));
  assert.ok((await labels("axis g bottom range=0.. ")).includes("label"));
  for (const source of [
    "fit y model=line bounds=(a=0.. ",
    "fit y points=x[2.. ",
    range + "x + ",
  ]) {
    const nestedOperands = await labels(source);
    assert.ok(nestedOperands.includes("x") && !nestedOperands.includes("into"));
  }

  const operands = await labels("plot g y yerr=2 * ");
  assert.ok(
    operands.includes("x") &&
      operands.includes("sqrt") &&
      !operands.includes("style"),
  );
  assert.ok((await labels("plot g y yerr=2 * x ")).includes("style"));

  const nested =
    "for d in folders(root) do\n    for s in folders(d) do\n        plot g s.";
  assert.deepEqual(await labels(nested), ["signal"]);
  const inner = await language.inspect({
    kind: "figc",
    source: nested + "signal",
    cursor: { line: 3, column: 19 },
  });
  assert.equal(inner.hover.entry.path, "root.scans.run.signal");
  assert.deepEqual(await labels(nested + "signal\n    end\n    plot g s."), []);

  assert.deepEqual(await labels("help cus"), ["custom"]);
  assert.deepEqual((await hoverName("help custom", "custom")).entry.params, [
    "alpha",
    "beta",
  ]);
  assert.equal((await hoverName("plot g y style=line", "line")).kind, "value");
  assert.equal((await hoverName("plot g y color=blue", "blue")).kind, "color");
  assert.equal(
    (await hoverName("array model = line", "line")).entry.path,
    "root.line",
  );
  assert.equal(
    (await hoverName("fit y model=line", "line")).topic.kind,
    "model",
  );

  const first = language.inspect(query("pl"));
  const previous = worker.last;
  const second = language.inspect(query("gr"));
  const fake = { kind: "result", inspection: {} };
  worker.onmessage({ data: { ...previous, ...fake } });
  worker.onmessage({ data: { ...worker.last, ...fake, revision: 0 } });
  await assert.rejects(first, { name: "AbortError" });
  assert.equal((await second).completion.items[0].label, "graph");
  const controller = new AbortController();
  const cancelled = language.inspect(query("fit "), controller.signal);
  controller.abort();
  await assert.rejects(cancelled, { name: "AbortError" });
  const old = language.inspect(query("plot g "));
  assert.equal(
    language.replaceIndex(3, {
      folder: "root",
      entries: [vector("root.newdata")],
    }),
    true,
  );
  await assert.rejects(old, { name: "AbortError" });
  assert.equal(language.replaceIndex(2, index), false);
  assert.throws(
    () =>
      language.replaceIndex(4, {
        folder: "root",
        entries: [{ ...vector("root.bad"), shape: new Uint8Array(1) }],
      }),
    /dimensions/,
  );
  assert.deepEqual(await labels("plot g "), ["newdata"]);

  // A rejected update leaves both the current index and its request intact.
  const valid = labels("plot g ");
  for (const bad of [
    { graphs: new Float64Array(2) },
    { graphs: { g: [new Float64Array(2)] } },
    { sources: new Array(1) },
    { entries: [{ ...vector("root.bad"), shape: new Array(1) }] },
  ])
    assert.throws(() => language.replaceIndex(4, { ...index, ...bad }), TypeError);
  assert.deepEqual(await valid, ["newdata"]);

  const { sources, graphs, cases } = JSON.parse(
    await readFile(new URL("registries.json", fixture)),
  );
  sources.samples = new Float64Array(2);
  graphs.g.samples = new Float64Array(2);
  assert.equal(language.replaceIndex(4, { ...index, sources, graphs }), true);
  sources.length = 0;
  graphs.g.length = 0;
  for (const { kind, source, errors } of cases) {
    const checked = await language.inspect({ kind, source });
    assert.deepEqual(
      checked.diagnostics.map((d) => [d.code, d.line, d.column, d.message]),
      errors,
      source,
    );
  }
  assert.deepEqual(await labels("plot "), ["g", "x"]);
  assert.deepEqual(await labels("style g "), ["signal", "more"]);
  assert.deepEqual(await labels("unplot x "), ["matrix"]);
  assert.deepEqual(await labels("style constructor "), []);
  assert.deepEqual(await hover("plot x y", 6), { label: "x", kind: "graph" });
  assert.equal(await hover("plot y x", 6), undefined);
  assert.equal(await hover("graph x", 7), undefined);
  assert.equal(await hover("source x", 8), undefined);
  assert.deepEqual(await hover("style x matrix", 9), { label: "matrix", kind: "trace" });
  assert.equal(await hover("style g matrix", 9), undefined);
  // Use the same statement order as the checker, including a command
  // that failed to parse and a valid command after the cursor.
  const inspectLast = (source) => {
    const document = query(source);
    document.cursor.column--;
    return language.inspect(document);
  };
  const removed = await inspectLast("unplot g signal\nstyle g signal");
  assert.deepEqual(removed.diagnostics.map((d) => d.code), ["E3001"]);
  assert.equal(removed.hover, undefined);
  assert.deepEqual(await labels("unplot g signal\nstyle g "), ["more"]);
  assert.deepEqual(await labels("unplot g signal[\nstyle g s"), ["signal"]);
  assert.deepEqual(await labels("graph g replace=true\nstyle g "), []);
  assert.deepEqual(await labels("graph g\nstyle g s"), ["signal"]);
  const localGraph = "graph localGraph\nplot localGraph y\n";
  assert.deepEqual(await labels(localGraph + "plot loc"), ["localGraph"]);
  assert.deepEqual(await labels(localGraph + "style localGraph "), ["y"]);
  const created = await inspectLast(localGraph + "style localGraph y");
  assert.deepEqual(created.diagnostics, []);
  assert.deepEqual(created.hover, { label: "y", kind: "trace" });
  assert.deepEqual(
    await labels('plot g absent as="newTrace"\nstyle g n'),
    [],
  );
  assert.deepEqual(
    await labels('plot g y as="newTrace"\nstyle g n'),
    ["newTrace"],
  );
  const middle = await language.inspect({
    kind: "figc",
    source: "source local\nunplot g\n    signal\ngraph g replace=true",
    cursor: { line: 3, column: 6 },
  });
  assert.deepEqual(middle.hover, { label: "signal", kind: "trace" });
  const localSource = 'source local\nload "a.csv" from=';
  assert.deepEqual(await labels(localSource + "loc"), ["local"]);
  const unfinished = 'for i in 1..2 do\n    source local\n    load "a" from=l';
  const editing = await language.inspect(query(unfinished));
  assert.deepEqual(editing.completion.items.map((item) => item.label), ["local"]);
  assert.deepEqual(editing.diagnostics.map((d) => d.code), ["E1010"]);
  assert.deepEqual((await inspectLast(unfinished + "ocal")).hover, {
    label: "local", kind: "source",
  });
  // Even the last incomplete statement belongs to the body. Empty and
  // invalid loops discard its declarations once the cursor passes end.
  for (const iterable of ["folders(root.scans.run)", "3..2", "folders(absent)"]) {
    const header = "for d in " + iterable + " do\n    source local\n";
    for (const prefix of ["", "l"]) {
      const input = header + '    load "a" from=' + prefix;
      const result = await language.inspect({ ...query(input), source: input + "\nend" });
      assert.deepEqual(
        result.completion.items.map((item) => item.label),
        prefix ? ["local"] : ["local", "raw"],
        iterable,
      );
    }
    assert.deepEqual(
      await labels(header + '    load "a" from=\nend\nload "b" from='),
      ["raw"],
    );
  }
  assert.deepEqual((await inspectLast(localSource + "local")).hover, {
    label: "local", kind: "source",
  });
  assert.deepEqual(await labels('load "a.csv" from='), ["raw"]);
  assert.deepEqual(await labels("style g s"), ["signal"]);
  const partial = await language.inspect(query('\uFEFFload "🚀.csv" from=ra'));
  assert.deepEqual(partial.completion, {
    from: 19, to: 21, items: [{ label: "raw", kind: "source" }],
  });
  assert.deepEqual(await hover('\uFEFFload "🚀.csv" from=raw', 19), {
    label: "raw", kind: "source",
  });
  const known = query('load "🚀.csv" from=raw\nstyle g signal color=red');
  assert.deepEqual((await language.inspect(known)).diagnostics, []);
  assert.equal(language.replaceIndex(5, { ...index, sources: [], graphs: {} }), true);
  assert.deepEqual(
    (await language.inspect(known)).diagnostics.map((d) => [d.code, d.line]),
    [["E3001", 1], ["E3001", 2]],
  );
  assert.deepEqual(await labels("plot "), []);
  const obsolete = language.inspect(known);
  assert.equal(language.replaceIndex(6, undefined), true);
  await assert.rejects(obsolete, { name: "AbortError" });
  assert.equal(language.replaceIndex(5, index), false);
  assert.deepEqual((await language.inspect(known)).diagnostics, []);
  assert.deepEqual(await labels("plot g "), []);
  assert.deepEqual(await labels("pl"), ["plot"]);
  assert.deepEqual(await labels(localSource), ["local"]);
  assert.deepEqual(await labels(localGraph + "style localGraph "), ["y"]);
  const pending = language.inspect(query("let "));
  language.dispose();
  await assert.rejects(pending, /closed/);
  assert.deepEqual(
    await plot.cells({ row: 0, rows: 1, column: 0, columns: 1 }),
    [[0]],
  );
}
