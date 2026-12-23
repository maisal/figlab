// Run the built language and compute workers on separate Node threads.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { checkLanguage } from "./check-language.mjs";
import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads";

const dist = new URL("../web/dist/", import.meta.url);
globalThis.crossOriginIsolated = false;
globalThis.SharedArrayBuffer = undefined;
globalThis.fetch = async (url) => {
  assert.ok(url.href.startsWith(dist.href));
  const type = url.href.endsWith(".wasm") ? "application/wasm" : "font/ttf";
  return new Response(await readFile(url), { headers: { "Content-Type": type } });
};

if (!isMainThread) {
  globalThis.postMessage = (data, { transfer }) => {
    if (data.kind === "points" || data.kind === "preview") {
      assert.equal(transfer.length, 1);
      assert.equal(transfer[0], data.points);
    }
    if ("cells" in data) assert.deepEqual(transfer, [data.cells]);
    parentPort.postMessage(data, transfer);
    if ("cells" in data) assert.equal(data.cells.byteLength, 0);
    if ("points" in data) assert.equal(data.points.byteLength, 0);
  };
  await import(workerData);
  let reading;
  parentPort.on("message", ({ data, name, lastModified, bindings }) => {
    if (bindings) {
      data.sources = data.sources.map(([source, blob], index) => {
        const { name, lastModified } = bindings[index];
        const file = new File([blob], name, { lastModified });
        if (name === "oversized.csv") {
          Object.defineProperty(file, "size", { value: 500_000_001 });
          file.slice = () => { throw new Error("unexpected read"); };
        }
        if (name === "cancel-load.csv") {
          // Hold a read until the bridge's AbortSignal reaches this worker.
          file.slice = (...args) => ({
            arrayBuffer: async () => {
              await new Promise((resolve) => {
                reading = { id: data.id, resolve };
                parentPort.postMessage({ kind: "reading", id: data.id });
              });
              return blob.slice(...args).arrayBuffer();
            },
          });
        }
        return [source, file];
      });
    }
    // Node clones a File as a Blob. Restore the two File metadata fields.
    if ("file" in data) {
      data.file = new File([data.file], name, { lastModified });
      if (name === "oversized.csv") {
        Object.defineProperty(data.file, "size", {value: 500_000_001});
        data.file.slice = () => { throw new Error("unexpected read"); };
      }
      if (name === "reserved.csv") {
        const prefix = data.file.slice(0);
        Object.defineProperty(data.file, "size", { value: 500_000_000 });
        data.file.slice = (start, end) => {
          assert.deepEqual([start, end], [0, 256 * 1024]);
          return prefix;
        };
      }
      if (name === "unreadable.csv") {
        data.file.slice = () => {
          throw new Error("file is no longer available");
        };
      }
    }
    globalThis.onmessage({ data });
    if (data.kind === "cancel" && reading?.id === data.id) {
      reading.resolve();
      reading = undefined;
    }
  });
} else {
  test("language service while a compute fit is pending", { timeout: 15000 }, async (t) => {
    await checkLanguage(t, dist, import.meta.url);
  });

  test("render wasm keeps trace boundaries and colors in the draw buffer and SVG", async (t) => {
    const manifest = JSON.parse(await readFile(new URL(".vite/manifest.json", dist)));
    const render = await import(new URL(manifest["wasm/render.js"].file, dist));
    const { memory } = await render.default();
    const renderer = new render.Renderer(await readFile(new URL("fonts/Arimo-Regular.ttf", dist)));
    t.after(() => renderer.free());
    const [create, add] = JSON.parse(await readFile(new URL("../tests/graph/operations.json", import.meta.url)));
    create.graph.axes.left.label = "value";
    const second = structuredClone(add);
    second.trace.id = "other";
    second.trace.y = "root.other";
    second.trace.style.color = "#1f77b4";
    const model = [create, add, second].reduce(
      (json, op) => render.apply_operation(json, JSON.stringify(op)),
      "[]",
    );
    const graph = JSON.stringify(JSON.parse(model)[0]);
    const points = new Float64Array([0, -10, 4, 0, 0, 2, 1, 4, 2, NaN, 3, 6, 4, 10]);
    const counts = new Uint32Array([2, 5]);
    const address = renderer.draw_lines(graph, points, counts);
    const bytes = new DataView(memory.buffer, address, renderer.draw_len());
    assert.equal(bytes.getUint16(4, true), 2);
    const strokes = bytes.getUint32(54, true);
    const lines = [];
    let offset = 58;
    for (let i = 0; i < strokes; i++) {
      const [kind, r, g, b] = new Uint8Array(bytes.buffer, address + offset, 4);
      const n = bytes.getUint32(offset + 12, true);
      if (kind === 2) lines.push([r, g, b, n]);
      offset += 16 + n * 16;
    }
    assert.deepEqual(lines, [[0, 0, 0, 2], [31, 119, 180, 2], [31, 119, 180, 2]]);
    const svg = renderer.export_svg_lines(graph, points, counts);
    assert.equal(svg.match(/class="trace"/g)?.length, 3);
    assert.equal(svg.match(/stroke="#1f77b4"/g)?.length, 2);
    assert.match(svg, />value<\/text>/);
    const draw = (pairs, lengths) => renderer.draw_lines(graph, pairs, new Uint32Array(lengths));
    assert.throws(() => draw(points, [7]), /one point array per trace/);
    assert.throws(() => draw(points.subarray(1), [2, 5]), /complete xy pairs/);
    for (const lengths of [[0, 6], [2, 6], [1, 0xffffffff]]) {
      assert.throws(() => draw(points, lengths), /counts do not match/);
    }
    // The empty first trace still occupies its own place in drawing order.
    const onlyBlue = renderer.export_svg_lines(graph, points.subarray(4), new Uint32Array([0, 5]));
    assert.equal(onlyBlue.match(/class="trace" stroke="#1f77b4"/g)?.length, 2);
  });

  test("drop, ordered graph operations, transfer, draw and SVG", { timeout: 15000 }, async (t) => {
    globalThis.document = { baseURI: dist.href };
    const manifest = JSON.parse(await readFile(new URL(".vite/manifest.json", dist)));
    const load = (entry) => import(new URL(manifest[entry].file, dist));
    const { createPlotBridge } = await load("src/bridge.ts");
    const { default: init } = await load("wasm/render.js");
    const events = [];
    const sizes = [];
    let lastY;
    let rejectTrace = false;
    let checkOrder = true;
    let invalidResolution = false;
    let workerFailure = false;
    let abortApply;
    let holdFit;
    const abortImport = new AbortController();

    globalThis.Worker = class {
      constructor(url, options) {
        assert.equal(options.type, "module");
        this.thread = new Worker(new URL(import.meta.url), { workerData: url.href });
        this.thread.on("error", (error) => this.onerror(error));
        this.thread.on("message", (data) => {
          if (data.kind === "reading") {
            abortImport.abort();
            return;
          }
          if (this.held) {
            // A deliberately premature point request must fail before the
            // worker can issue a second graph operation or return any points.
            assert.equal(data.id, -1);
            assert.equal(data.kind, "failed");
            this.thread.postMessage({ data: this.held });
            this.held = undefined;
            checkOrder = false;
            return;
          }
          if (data.kind === "apply") {
            events.push(data.operation.kind);
            if (data.id === abortApply?.id) {
              abortApply.controller.abort();
              abortApply = undefined;
            }
            if (rejectTrace && data.operation.kind === "addTrace") {
              data.operation.graph = "missing";
            }
          } else if (data.kind === "points") {
            sizes.push(data.points.byteLength / 16);
            lastY = new Float64Array(data.points).at(-1);
          } else if (data.kind === "fit" && holdFit) {
            const release = holdFit;
            holdFit = undefined;
            // A reply from the previous request cannot settle this one.
            this.onmessage({ data: { ...data, id: -1, kind: "failed", error: "stale" } });
            release(() => this.onmessage({data}));
            return;
          } else events.push(data.kind);
          this.onmessage({ data });
        });
      }
      postMessage(data) {
        if (workerFailure) {
          this.onerror({});
          return;
        }
        if (data.kind === "import") {
          const bindings = data.sources.map(([, file]) => ({ name: file.name, lastModified: file.lastModified }));
          this.thread.postMessage({ data, bindings });
          return;
        }
        if (data.kind === "open" || data.kind === "preview" || data.kind === "inspect") {
          assert.ok(data.file instanceof File);
          const { name, lastModified } = data.file;
          if (data.kind === "open" && name === "abort.csv") abortApply.id = data.id;
          this.thread.postMessage({ data, name, lastModified });
          return;
        }
        if (data.kind === "applied" && checkOrder) {
          this.held = data;
          // Neither a different request nor a different step may release the wait.
          this.thread.postMessage({ data: { ...data, id: -1 } });
          this.thread.postMessage({ data: { ...data, step: 1 } });
          this.thread.postMessage({
            data: {
              kind: "points",
              id: -1,
              paths: [["root.time", "root.signal"]],
              target: { kind: "svg", widthPt: 100 },
            },
          });
          return;
        }
        if (data.kind === "points") {
          events.push(data.target.kind);
          if (invalidResolution) data.target.columns = 0;
        }
        this.thread.postMessage({ data });
      }
      terminate() {
        return this.thread.terminate();
      }
    };

    const bridge = await createPlotBridge();
    t.after(() => bridge.dispose());
    const { memory } = await init();
    assert.ok(memory.buffer instanceof ArrayBuffer);
    const fixture = (path) => readFile(new URL("../tests/" + path, import.meta.url));
    const file = new File([await fixture("import/utf8_bom.csv")], "utf8_bom.csv");

    // Source grants cross the worker boundary as File objects. Failures
    // must not publish a folder or overwrite an earlier import.
    const raw = new Map([["raw", new File([await fixture("lang/imports/inputs/raw/pulse.csv")], "pulse.csv")]]);
    await assert.rejects(bridge.runImport("source raw", new Map()), /1:8: E5007/);
    const direct = 'load "pulse.csv" from=raw into=root.scan';
    await assert.rejects(bridge.runImport(direct, raw), /E3001/);
    assert.deepEqual(await bridge.runImport("source raw", raw), ["root"]);
    await assert.rejects(bridge.runImport(direct, raw), /1:6: E3008/);
    assert.deepEqual(await bridge.runImport("source raw", raw), ["root"]);
    const replay = direct + " names=[x, rate, col3, col4, col5]";
    const paths = ["root", "root.scan", ...["col3", "col4", "col5", "rate", "x"].map((n) => "root.scan." + n)];
    assert.deepEqual(await bridge.runImport(replay, raw), paths);
    assert.match(await bridge.history(), /into=root.scan/);
    assert.equal((await bridge.runCommand("root.scan.x[0]")).log.length,1);
    await assert.rejects(bridge.runImport(replay, raw), /E3008/);
    await assert.rejects(bridge.runImport(replay + " replace=true", new Map()), /1:6: E5007/);
    assert.deepEqual(await bridge.runImport(replay + " replace=true", raw), paths);
    // Only the preview prefix fits beside the imported columns.
    const reserved = new File(["x,y\n1,2\n3,4\n"], "reserved.csv");
    await assert.rejects(bridge.open(reserved), /import memory budget/);
    const prefix = await bridge.inspect(reserved, {});
    assert.equal(prefix.partial, true);
    assert.deepEqual(prefix.cells, [[1, 3], [2, 4]]);
    await assert.rejects(bridge.inspect(new File([], "oversized.csv"), {}), /import memory budget/);
    const interrupted = new Map([["raw", new File(["x,y\n1,2\n"], "cancel-load.csv")]]);
    await assert.rejects(
      bridge.runImport('load "cancel-load.csv" from=raw into=fresh', interrupted, abortImport.signal),
      /Import cancelled/,
    );
    assert.deepEqual(await bridge.runImport("source raw", raw), paths);
    const huge = new Map([["raw", new File([], "oversized.csv")]]);
    await assert.rejects(bridge.runImport('load "oversized.csv" from=raw', huge), /import memory budget/);
    assert.deepEqual(await bridge.runImport("source raw", raw), paths);
    events.splice(0);

    await assert.rejects(bridge.open(new File(["date1,date2\n2026-02-01T01:00:00,2026-02-01T01:00:01\n"], "bad.csv")), {
      message: "E5007: cannot read or write 'bad.csv': choose a numeric pair or a text category",
    });
    const { graph } = await bridge.open(file);
    assert.equal(checkOrder, false);
    assert.deepEqual(events.splice(0), ["failed", "createGraph", "addTrace", "opened"]);
    assert.deepEqual(graph, JSON.parse(await fixture("graph/figure.json")));
    graph.traces.length = 0; // A caller gets a snapshot.
    const svg = await bridge.svg();
    assert.match(svg, /<svg/);
    assert.match(svg, />signal<\/text>/);
    let paints = 0;
    const paint = (view) => {
      paints++;
      assert.equal(view.buffer, memory.buffer);
      assert.equal(view.getUint32(0), 0x464c4447); // FLDG
      assert.equal(view.getUint16(4, true), 2);
    };
    await bridge.draw(1, paint);
    const old = memory.buffer;
    memory.grow(1);
    assert.equal(old.byteLength, 0);
    await bridge.draw(640, paint);
    assert.equal(await bridge.svg(), svg);
    assert.deepEqual(sizes, [20, 3, 20, 20]);
    assert.deepEqual(events.splice(0), ["svg", "screen", "screen", "svg"]);

    const second = new File(["a,b\n1,2\n2,4\n"], "second.csv");
    rejectTrace = true;
    await Promise.all([
      assert.rejects(bridge.open(second), /E3001.*missing/),
      assert.rejects(bridge.draw(640, paint), /E3001.*missing/),
      assert.rejects(bridge.svg(), /E3001.*missing/),
    ]);
    assert.deepEqual(events.splice(0), ["createGraph", "addTrace", "failed"]);
    assert.equal(await bridge.svg(), svg);
    rejectTrace = false;
    await assert.rejects(
      bridge.open(second, undefined, { names: ["v", "v"] }),
      /E3008: name exists/,
    );
    for (const [name, bytes, message] of [
      ["case.csv", "v,V\n1,2\n", "E3003: case conflict"],
      ["mixed-case.csv", "v,v,V\n1,2,3\n", "E3003: case conflict"],
      [
        "short.csv",
        "t\n1\n",
        "E5007: cannot read or write 'short.csv': cannot find a table with two or more columns",
      ],
      [
        "descending.csv",
        "t,v\n2,1\n1,2\n",
        "E5007: cannot read or write 'descending.csv': the x array is not in ascending order",
      ],
      [
        "unreadable.csv",
        "t,v\n1,2\n",
        "E5007: cannot read or write 'unreadable.csv': file is no longer available",
      ],
    ]) {
      await assert.rejects(bridge.open(new File([bytes], name)), { message });
    }
    assert.equal(await bridge.svg(), svg);
    invalidResolution = true;
    await assert.rejects(bridge.draw(640, paint), {
      message: "E5007: cannot read or write 'utf8_bom.csv': invalid plot resolution",
    });
    invalidResolution = false;

    // Neither a bad width nor a paint exception cancels the next request.
    const fail = () => {
      throw new Error("paint failed");
    };
    const before = paints;
    const results = await Promise.all([
      assert.rejects(bridge.draw(0, paint), /Invalid plot width/),
      bridge.draw(640, paint),
      assert.rejects(bridge.draw(640, fail), /paint failed/),
      bridge.draw(640, paint),
      bridge.svg(),
    ]);
    assert.equal(paints, before + 2);
    assert.equal(results[4], svg);

    // A fresh drop starts a new sequence even before the queue drains.
    const queued = await Promise.all([
      assert.rejects(bridge.open(new File([], "empty.csv")), /E5007/),
      assert.rejects(bridge.svg(), /E5007/),
      bridge.open(second),
      bridge.draw(320, paint),
    ]);
    assert.equal(queued[2].graph.axes.left.label, "b");
    assert.notEqual(await bridge.svg(), svg);
    // A fresh table owns its columns. A failed edit cannot replace its graph.
    const mixed = await bridge.open(new File([
      "t,if,signal,state\n0,4,10,on\n1,3,11,off\n2,,12,on\n3,1,13,off\n"
    ], "mixed.csv"));
    assert.deepEqual(mixed.selection, { x: "t", y: ["col2", "signal"] });
    assert.equal(mixed.columns[1].label, "if");
    assert.equal(mixed.columns[1].missing, 1);
    assert.equal(mixed.columns[1].min, 1);
    assert.equal(mixed.columns[1].max, 4);
    assert.equal(mixed.columns[3].type, "string");
    const range = {row: 1, rows: 2, column: 1, columns: 3};
    assert.deepEqual(await bridge.cells(range), [[3, null], [11,12], ["off","on"]]);
    for (const invalid of [{row: -1}, {row:3}, {rows:0}, {column:0.5}, {columns:4}, {rows: 2**32+1}]) {
      await assert.rejects(bridge.cells({...range, ...invalid}), /Invalid table range/);
    }
    assert.match(mixed.summary, /UTF-8.*comma-separated.*header/);
    const overlay = await bridge.svg();
    assert.match(overlay, /#1f77b4/);
    await bridge.draw(640, paint);
    await Promise.all([
      assert.rejects(bridge.select({ x: "col2", y: ["signal"] }), /ascending order/),
      assert.rejects(bridge.svg(), /ascending order/),
    ]);
    await assert.rejects(bridge.select({x:"t",y:["state"]}), /Invalid column/);
    assert.equal(await bridge.svg(), overlay);
    const view = { bounds:null, hidden: ["signal"], logX:false, logY:false };
    let effective;
    const capture = (data, ranges) => { paint(data); effective = ranges; };
    await bridge.draw(640, capture, view);
    assert.equal(effective[0], 0);
    assert.ok(effective[3] < 5); // excludes the hidden 10 to 13
    await bridge.draw(640, capture, { ...view, hidden:["signal", "col2"] });
    assert.deepEqual(effective, [0,1,0,1]);
    await bridge.draw(640, capture, { ...view, logX:true });
    assert.equal(effective[0], 0); // first positive x is 1
    assert.ok(effective[1] > 0.47 && effective[1] < 0.48);
    const bounds = [1,2,2,4];
    await bridge.draw(640, capture, { ...view, bounds });
    assert.deepEqual(effective, bounds);
    await assert.rejects(bridge.draw(640, capture, { ...view, bounds:[2,1,0,1] }), /invalid x range/);
    assert.equal(await bridge.svg(), overlay);
    // Choose a point skipped by first/min/max/last selection. Query the
    // original column, preserving row indices and visible trace order.
    await bridge.draw(1,paint);
    const query = { bounds:[0,3,0,15],width:300,height:150,x:100,y:40,logX:false,logY:false,unified:false };
    const pairs = [["root.t","root.col2"],["root.t","root.signal"]];
    const exactHit = await bridge.hover(pairs,query);
    assert.equal(exactHit.length,1);
    assert.equal(exactHit[0].index,1);
    assert.equal(exactHit[0].series,1);
    assert.equal(exactHit[0].y,11);
    assert.deepEqual(await bridge.hover(pairs.slice(0,1),query),[]);
    const hits = await bridge.hover(pairs,{...query,unified:true});
    assert.deepEqual(hits.map(p=>[p.index,p.x,p.y]),[[1,1,3],[1,1,11]]);
    await assert.rejects(bridge.hover(pairs,{...query,width:0}),/E5007/);
    assert.equal(await bridge.svg(),overlay);
    const changed = await bridge.select({x:"signal",y:["col2"]});
    assert.equal(changed.graph.axes.bottom.label, "signal");
    assert.doesNotMatch(await bridge.svg(), /#1f77b4/);
    await bridge.open(new File(["x,a,b\n1,1,-1\n2,10,-2\n3,100,-3\n"], "log.csv"));
    const onLog = { ...view, hidden:[], logY:true };
    await bridge.draw(640, capture, onLog);
    assert.ok(effective[3] > 2);
    await bridge.draw(640, capture, {...onLog, hidden:["a"]});
    assert.deepEqual(effective,[0,1,0,1]);
    await bridge.draw(640, capture, {...onLog, hidden:["a","b"], bounds});
    assert.deepEqual(effective,bounds);
    await bridge.draw(640, capture, {...onLog, hidden:["b"]});
    assert.ok(effective[3] > 2);
    const fixed = [1.1,2.7,0.1,1.8];
    const visible = await bridge.applyView({ ...onLog, hidden:["b"], bounds:fixed });
    assert.deepEqual(visible.axes.bottom.range, fixed.slice(0,2));
    assert.equal(visible.axes.left.scale, "log");
    assert.equal(visible.traces[1].visible, false);
    assert.equal(visible.traces.length,2);
    await bridge.draw(640, capture);
    assert.deepEqual(effective,fixed);
    const savedLog = await bridge.svg();
    assert.match(savedLog,/class="trace"/);
    assert.doesNotMatch(savedLog,/#1f77b4/);
    await assert.rejects(bridge.applyView({ ...onLog, bounds:[1,2,4,4] }));
    await bridge.draw(450, capture,{ ...onLog, hidden:["a"] });
    assert.equal(await bridge.svg(),savedLog);
    await bridge.applyView({...onLog, hidden:["a"]});
    assert.doesNotMatch(await bridge.svg(), /class="trace"/);
    await bridge.applyView({...onLog, hidden:["a","b"]});
    assert.doesNotMatch(await bridge.svg(), /class="trace"/);
    const hardness = await fixture("figures/fig05-grouped-bars/data/hardness.csv");
    const grouped = await bridge.open(new File([hardness], "hardness.csv"));
    assert.deepEqual(grouped.selection, {x:"material", y:["as_grown","annealed"], bars:"group"});
    assert.deepEqual(grouped.graph.axes.bars.labels, ["Fe","Co","Ni","Cu","Zn"]);
    const groupedSvg = await bridge.svg();
    assert.equal(groupedSvg.match(/class="trace"/g).length, 10);
    await bridge.draw(640,capture);
    assert.deepEqual(effective, [-0.5,4.5,0,2.52]);
    const barPairs = grouped.graph.traces.map(t=>[t.x,t.y]);
    const atFe = { ...query, bounds:effective, width:500, height:300, x:63, y:250 };
    assert.deepEqual((await bridge.hover(barPairs,atFe)).map(hit=>[hit.series,hit.x,hit.y]), [[1,0,1.2]]);
    assert.deepEqual((await bridge.hover(barPairs,{...atFe,unified:true})).map(hit=>hit.y), [1.8,1.2]);
    await bridge.draw(640,capture,{...view,hidden:["as_grown"]});
    assert.ok(effective[3]<2);
    await assert.rejects(bridge.draw(640,capture,{...view,logX:true}), /E5010/);
    await assert.rejects(bridge.draw(640,capture,{...view,bounds}), /E5010/);
    rejectTrace = true;
    await assert.rejects(bridge.select({x:"material",y:[],bars:"count"}),/E3001/);
    rejectTrace = false;
    assert.equal(await bridge.svg(),groupedSvg);
    await assert.rejects(bridge.applyView({...view,logX:true,hidden:[]}), /E5010/);
    await assert.rejects(bridge.applyView({...view,bounds,hidden:[]}), /E5010/);
    assert.equal(await bridge.svg(),groupedSvg);
    await bridge.applyView({...onLog,hidden:["as_grown"]});
    const hiddenBars = await bridge.svg();
    assert.equal(hiddenBars.match(/class="trace"/g).length,5);
    assert.match(hiddenBars,/#1f77b4/);
    await bridge.draw(640,capture);
    assert.ok(effective[2]<0 && effective[3]<1);
    await bridge.applyView({...view,hidden:[]});
    assert.equal(await bridge.svg(),groupedSvg);
    const stacked = await bridge.select({...grouped.selection,bars:"stack",order:"value"});
    assert.deepEqual(stacked.graph.axes.bars.labels, ["Co","Fe","Ni","Cu","Zn"]);
    await bridge.draw(640,capture);
    assert.ok(Math.abs(effective[3]-4.515)<1e-10);
    assert.notEqual(await bridge.svg(),groupedSvg);
    // Return the new hover labels before a subsequent request redraws.
    await bridge.open(new File(["material,a\nFe,1\nNi,2\n"],"bar.csv"));
    const relabeled = await bridge.runCommand('material[0] = "Cu"');
    assert.deepEqual(relabeled.graph.axes.bars.labels, ["Ni","Cu"]);
    const unplottable = await bridge.runCommand('array material = ["Au"]');
    assert.equal(unplottable.graph, undefined);
    assert.match(unplottable.warning, /Cannot update the plot/);
    assert.match(await bridge.history(), /array material = \["Au"\]/);
    const repaired = await bridge.runCommand('array material = ["Au", "Ag"]');
    assert.deepEqual(repaired.graph.axes.bars.labels, ["Au","Ag"]);
    const counts = await bridge.open(new File(["group,a\nFe,1\nNi,2\nFe,3\n,4\nCo,5\nNi,6\n"], "repeat.csv"));
    assert.equal(counts.selection.bars,"group");
    assert.equal((await bridge.svg()).match(/class="trace"/g).length,5);
    const count = {x:"group",y:[],bars:"count"};
    assert.deepEqual((await bridge.select(count)).graph.axes.bars.labels,["Fe","Ni","Co"]);
    assert.deepEqual((await bridge.select({...count,order:"name"})).graph.axes.bars.labels,["Co","Fe","Ni"]);
    assert.deepEqual((await bridge.select({...count,order:["Ni","Co","Fe"]})).graph.axes.bars.labels,["Ni","Co","Fe"]);
    const countSvg = await bridge.svg();
    assert.equal(countSvg.match(/class="trace"/g).length,3);
    for (const order of [["Ni"],["Ni","Fe","Fe"],["Fe","Ni","Au"]])
      await assert.rejects(bridge.select({...count,order}),/E5007/);
    assert.equal(await bridge.svg(),countSvg);
    const hist = {x:"a",y:[],bars:"histogram",bins:2};
    for (const bins of [0,0.1,100001]) await assert.rejects(bridge.select({...hist,bins}),/E5007/);
    assert.equal(await bridge.svg(),countSvg);
    const histogram = await bridge.select(hist);
    assert.deepEqual(histogram.graph.axes.bars, {kind:"histogram",bins:2,width:2.5});
    const histogramSvg = await bridge.svg();
    assert.equal(histogramSvg.match(/class="trace"/g).length,2);
    await bridge.draw(640,capture);
    assert.deepEqual(effective,[1,6,0,3.15]);
    const firstBin = await bridge.hover([["root.a","root.a"]],{...query,bounds:effective,x:75,y:80});
    assert.deepEqual(firstBin.map(hit=>[hit.x,hit.y]),[[2.25,3]]);
    await bridge.draw(640,capture,{...view,bounds:[1,2,0,1]});
    assert.deepEqual(effective,[1,2,0,1]);
    assert.equal(await bridge.svg(),histogramSvg);
    await bridge.applyView({...view,bounds:[1,2,0,1],hidden:[]});
    assert.equal((await bridge.svg()).match(/class="trace"/g).length,1);
    await bridge.draw(640,capture);
    assert.deepEqual(effective,[1,2,0,1]);
    const signed = await bridge.open(new File(["material,a,b\nFe,3,-1\nCo,1,-2\n"],"signed.csv"));
    assert.equal(signed.selection.bars,"group");
    await bridge.draw(640,capture,{...onLog,hidden:["a"]});
    assert.deepEqual(effective,[-0.5,1.5,0,1]);
    await bridge.draw(640,capture,{...onLog,hidden:["a","b"]});
    assert.deepEqual(effective,[-0.5,1.5,0,1]);
    await bridge.applyView({...onLog,hidden:["a"]});
    const emptyBars = await bridge.svg();
    assert.match(emptyBars,/>Fe</);
    assert.doesNotMatch(emptyBars,/class="trace"/);
    await bridge.select({...signed.selection,y:["b"]});
    await assert.rejects(bridge.applyView(onLog),/log scale needs positive/);
    await assert.rejects(bridge.draw(640,capture,onLog), /log scale needs positive/);
    const dated = await bridge.open(new File([await fixture("import/datetime.csv")], "datetime.csv"));
    assert.equal(dated.selection.x, "timestamp");
    assert.equal(dated.columns[0].min, "2026-03-01 00:00:00");
    assert.equal(dated.graph.axes.xTimeOrigin, Date.UTC(2026, 2, 1) / 1000);
    const calendar = await bridge.svg();
    assert.match(calendar, /timestamp \(2026-03-01\)/);
    assert.match(calendar, /00:00:00/);
    const elapsed = await bridge.select({ ...dated.selection, elapsed: true });
    assert.equal(elapsed.graph.axes.xTimeOrigin, undefined);
    assert.equal(elapsed.columns[0].origin, Date.UTC(2026, 2, 1) / 1000);
    assert.match(await bridge.svg(), /elapsed s/);
    await bridge.select(dated.selection);
    assert.equal(await bridge.svg(), calendar);
    const [timestamps] = await bridge.cells({row: 1, rows: 1, column: 0, columns: 1});
    assert.deepEqual(timestamps,[Date.UTC(2026,2,1,1)/1000]);
    const spaced = await bridge.open(new File([
      "Device: X1\n2024-02-29 23:59:59,on,1\n2024-03-01 00:00:00,off,2\n",
    ], "space.csv"));
    assert.deepEqual(spaced.selection, { x: "col1", y: ["col3"] });
    assert.equal(spaced.columns[0].type, "datetime");
    assert.equal(spaced.columns[0].min, "2024-02-29 23:59:59");
    const midnight = Date.UTC(2024, 2, 1) / 1000;
    assert.deepEqual(await bridge.cells({ row: 0, rows: 2, column: 0, columns: 1 }), [
      [midnight - 1, midnight],
    ]);
    const across = await bridge.svg();
    assert.match(across, /2024-02-29 23:59:59/);
    assert.match(across, /2024-03-01 00:00:00/);
    await bridge.open(new File([
      "time,signal\n1969-12-31 23:59:59,1\n1970-01-01T00:00:00,2\n"
    ], "midnight.csv"));
    assert.equal(await bridge.svg(), (await fixture("figures/m3/midnight.svg")).toString());
    const original = await bridge.hover([["root.time","root.signal"]],{
      ...query,bounds:[0,1,0,3],x:0,y:100
    });
    assert.deepEqual(original.map(p=>[p.x,p.y,p.index]),[[-1,1,0]]);
    const exact = new File(["step,signal,mode\n0,-0,a\n1,1.2345678901234567,b\n2,inf,c\n3,-inf,\n"], "exact.csv");
    await bridge.open(exact);
    assert.deepEqual(await bridge.cells({row:0, rows:4, column:1, columns:2}), [
      [-0,1.2345678901234567,"inf","-inf"], ["a","b","c",null]
    ]);
    // Count UTF-8 bytes across a window and leave the worker usable after an error.
    const longText = "é".repeat(4 * 1024 * 1024);
    await bridge.open(new File(["x,y,text\n0,1,", longText, "\n1,2,z\n"], "long.csv"));
    const textRange = { row: 0, rows: 1, column: 2, columns: 1 };
    assert.deepEqual(await bridge.cells(textRange), [[longText]]);
    await assert.rejects(bridge.cells({ ...textRange, rows: 2 }), /E5007.*8 MiB/);
    assert.deepEqual(await bridge.cells({ ...textRange, row: 1 }), [["z"]]);
    assert.match(await bridge.svg(), /class="trace"/);
    const noHeader = await bridge.open(new File([await fixture("import/percent_comment_no_header.txt")], "data.txt"));
    assert.deepEqual(noHeader.selection, {x:"col1", y:["col2","col3"]});
    // Keep the Shift_JIS header and units but use an ascending x column.
    const bytes = await fixture("import/shift_jis.csv");
    const header = bytes.subarray(0, bytes.indexOf(10, bytes.indexOf(10) + 1) + 1);
    const sjis = await bridge.open(new File([header, "100,1.2\n200,1.5\n"], "shift.csv"));
    assert.match(sjis.summary, /Shift_JIS/);
    assert.equal(sjis.columns[0].unit, "K");
    assert.equal(sjis.columns[0].name, "col1");
    assert.match(await bridge.svg(), />col1<\/text>/);
    const extremes = await bridge.open(new File(["x,y,z\n0,1,inf\n1,2,-inf\n2,inf,inf\n"], "limits.csv"));
    assert.deepEqual(extremes.selection, { x: "x", y: ["y"] });
    assert.equal(extremes.columns[1].max, "inf");
    assert.equal(extremes.columns[2].min, "-inf");
    assert.equal(extremes.columns[2].missing, 0);
    assert.equal(extremes.columns[2].hasFinite, false);
    // A long repeated source name tests the guard without a huge allocation.
    const wide = new File([",".repeat(2000)], "x".repeat(100000));
    await assert.rejects(bridge.open(wide), /column summaries exceed the memory budget/);
    // The second slice includes the only nonzero y sample.
    const rows = "0,0\n".repeat(262144);
    await bridge.open(new File(["t,v\n", rows, "1,1\n"], "large.csv"));
    await bridge.draw(1, paint);
    assert.equal(sizes.at(-1), 2);
    assert.equal(lastY, 1);
    assert.deepEqual(await bridge.cells({row:262144, rows:1, column:0, columns:2}), [[1],[1]]);
    const complete = await bridge.svg();
    await assert.rejects(bridge.open(new File(["v,V\n", rows], "wide.csv")), /E3003: case conflict/);
    assert.equal(await bridge.svg(), complete);
    let previews = 0;
    const options = {
      signal: new AbortController().signal,
      preview(view, count) {
        paint(view);
        assert.ok(count > 0 && count < 262144);
        ++previews;
      },
    };
    const large = new File(["t,v\n", rows, "1,1\n"], "large.csv");
    const finished = await bridge.open(large, options);
    assert.equal(previews, 1);
    assert.equal(finished.columns[0].count, 262145);
    assert.equal(await bridge.svg(), complete);
    await assert.rejects(bridge.open(new File(["x,y\n0,1"], "oversized.csv")), /import memory budget/);
    const stopped = new AbortController();
    abortApply = {controller: stopped};
    await assert.rejects(bridge.open(
      new File(["x,z\n", rows, "1,99\n"], "abort.csv"),
      { signal: stopped.signal, preview() {} }
    ), /cancelled/);
    assert.equal(stopped.signal.aborted, true);
    assert.equal(await bridge.svg(), complete);
    assert.deepEqual(await bridge.cells({row:262144, rows:1, column:0, columns:2}), [[1],[1]]);
    await bridge.open(large);
    const cancel = new AbortController();
    await assert.rejects(bridge.open(large, {
      signal: cancel.signal,
      preview() { cancel.abort(); },
    }), /cancelled/);
    assert.equal(await bridge.svg(), complete);
    await assert.rejects(bridge.open(
      new File(["t,v\n",rows,"1,broken\n"], "late.csv"), options
    ), /E5007/);
    assert.equal(previews, 2);
    assert.equal(await bridge.svg(), complete);
    // Use the same names in the sample and the incremental reader.
    const repeated = new File(["v,v\n", rows, "1,9\n"], "repeated.csv");
    const preview = await bridge.inspect(repeated, {});
    assert.deepEqual(preview.columns.map(c => c.name), ["v", "col2"]);
    const full = await bridge.open(repeated, options);
    assert.deepEqual(full.selection, { x: "v", y: ["col2"] });
    assert.deepEqual(await bridge.cells({row:262144, rows:1, column:0, columns:2}), [[1],[9]]);
    const fallback = await bridge.open(new File(["t;v\n", "2;3\n".repeat(262145)], "values.txt"),options);
    assert.match(fallback.summary,/semicolon-separated/);
    assert.equal(fallback.columns[1].count,262145);
    const previous = await bridge.svg();
    const custom = new File(["// run 2\nstation\n0,0;1,5\n1,0;off\n2,0;2,5"], "run.txt");
    const overrides = {
      comment: "//", skip: 1, header: 0, decimal: "comma", sep: "semicolon",
      missing: ["off"], names: ["t","z"], encoding: "utf8",
    };
    const sample = await bridge.inspect(custom, overrides);
    assert.deepEqual(sample.cells, [[0,1,2],[1.5,null,2.5]]);
    assert.equal(sample.partial, false);
    assert.equal(sample.columns[1].name, "z");
    const short = await bridge.inspect(large, {});
    assert.equal(short.partial, true);
    assert.equal(short.cells[0].length, 5);
    await assert.rejects(bridge.inspect(custom, { ...overrides, skip: 100 }), /E5007/);
    assert.equal(await bridge.svg(), previous);
    const edited = await bridge.open(custom, undefined, overrides);
    assert.deepEqual(edited.selection, { x: "t", y: ["z"] });
    const saved = await bridge.svg();
    await assert.rejects(bridge.open(custom, undefined, { ...overrides, skip: 100 }), /E5007/);
    assert.equal(await bridge.svg(), saved);
    const timed = new File(["x,y\n0,2\n1,5\n2,8\n3,11\n"], "timed.csv");
    await bridge.open(timed);
    const originalHistory = await bridge.history();
    const optionsFit = {x:"x", y:"y", model:"line", range:[0,3]};
    const stoppedFit = new AbortController();
    const late = new Promise(resolve=>{holdFit=resolve;});
    const obsolete = bridge.fit(optionsFit, stoppedFit.signal);
    const respond = await late;
    stoppedFit.abort();
    respond();
    await assert.rejects(obsolete, /abort/i);
    assert.equal(await bridge.history(),originalHistory);
    // Queue commands in both orders around a delayed accepted reply.
    const reply = new Promise(resolve=>{holdFit=resolve;});
    const firstRead = bridge.runCommand("x[0]");
    const latest = bridge.fit(optionsFit, new AbortController().signal);
    const lastRead = bridge.runCommand("y[0]");
    const sendFit = await reply;
    await firstRead;
    sendFit();
    await Promise.all([latest,lastRead]);
    const recorded = await bridge.history();
    const snapshot = await bridge.editor();
    assert.equal(snapshot.history, recorded);
    assert.deepEqual(snapshot.index.graphs, { fig1: ["y"] });
    assert.deepEqual(snapshot.index.sources, ["raw"]);
    assert.deepEqual(snapshot.index.entries.find(e => e.path === "root.y"), {
      kind: "array", path: "root.y", type: "float64", shape: [4], coordinates: [false],
    });
    assert.match(recorded,/chisq=.*a=.* ± /);
    assert.match(recorded,/x\[0\]\nfit root\.y vs root\.x/);
    assert.match(recorded,/overlay="root\.fit1"\ny\[0\]/);
    await bridge.open(timed);
    const freshSignal = new AbortController().signal;
    const noFit=await bridge.svg();
    await bridge.fit(optionsFit,freshSignal);
    await assert.rejects(bridge.runCommand("missing"),/E3001/);
    await bridge.fit({...optionsFit,range:[0,2]},freshSignal);
    await bridge.fit({...optionsFit,range:[1,3]},freshSignal);
    await bridge.runCommand("x[0]");
    const previewResult=await bridge.fit({...optionsFit,preview:true},freshSignal);
    assert.equal(await bridge.svg({...previewResult,series:"y"}),noFit);
    const afterPreview=await bridge.history();
    assert.equal(afterPreview.match(/^fit /gm).length,1);
    assert.doesNotMatch(afterPreview,/into=root\.fit1 replace=true/);
    assert.match(afterPreview,/overlay=""\nexport .*\nstyle .*overlay="root.fit1"/);
    await bridge.replaceFunctions([new File(["fn twice(x) = 2*x\n"],"double.figf")]);
    const savedFiles = await bridge.editor();
    assert.equal(savedFiles.procedures["double.figf"], "fn twice(x) = 2*x\n");
    assert.ok(savedFiles.index.entries.some(e => e.kind === "function" && e.path === "twice"));
    assert.equal((await bridge.runCommand("twice(3)")).log.join("").trim(),"6");
    assert.match((await bridge.runCommand("help twice")).log.join(""),/twice/);
    await bridge.open(new File(["x,y,z\n0,2,4\n1,5,3\n2,8,2\n3,11,1\n"],"twice.csv"));
    for (const name of ["y","z"]){
      await bridge.runCommand("fit "+name+" vs x model=line range=0..3 into=root.f"+name);
      await bridge.runCommand('style fig1 '+name+' overlay="root.f'+name+'"');
    }
    assert.equal((await bridge.svg()).match(/class="trace"/g).length,4);
    assert.equal((await bridge.history()).match(/^\/\/ .*chisq=/gm).length,2);
    await bridge.open(timed);
    await bridge.select({x:"x",y:[],bars:"histogram",bins:3});
    const firstBars=await bridge.svg();
    await bridge.runCommand("array x = [0,1,1,20]");
    assert.notEqual(await bridge.svg(),firstBars);
    await bridge.open(new File(["time,rate\n2025-01-01 00:00:01,1\n2025-01-01 00:00:02,2\n"],"clock.csv"));
    await bridge.runCommand("array time = [0,1]");
    const beforeRejected=await bridge.history();
    await assert.rejects(bridge.svg(),/E4005/);
    assert.equal(await bridge.history(),beforeRejected);
    await bridge.open(new File(["x,y,z\n0,1,\n2,3,\n"],"editable.csv"));
    const revised = await bridge.runCommand("z[0] = 7");
    assert.equal(revised.quickColumns[2].missing, 1);
    assert.equal(revised.quickColumns[2].min, 7);
    assert.equal(revised.quickColumns[2].hasFinite, true);
    await bridge.select({x:"x", y:["z"]});
    const shorter = await bridge.runCommand("array root.y = [8]");
    assert.deepEqual(shorter.quickColumns, []);
    await assert.rejects(bridge.cells({row:1,rows:1,column:1,columns:1}), /Invalid table range/);
    await assert.rejects(bridge.select({x:"x", y:["y"]}), /Invalid column selection/);
    const selectedTable = new File(["x,y\n0,2\n1,5\n2,8\n3,11\n"],"visible.csv");
    await bridge.open(selectedTable);
    const otherData = new Map([["raw",new File(["x,y\n0,10\n1,20\n2,30\n3,40\n"],"other.csv")]]);
    await bridge.runCommand('load "other.csv" from=raw into=root.scan1',otherData);
    await bridge.runCommand("cd root.scan1");
    assert.equal((await bridge.editor()).index.folder, "root.scan1");
    await bridge.runCommand('load "other.csv" from=raw replace=true',otherData);
    await assert.rejects(bridge.runCommand('load "other.csv" from=raw into=root replace=true',otherData),/E3008/);
    const fitted = await bridge.fit(optionsFit,freshSignal);
    assert.ok(Math.abs(fitted.parameters[1].value-3)<1e-9);
    assert.deepEqual(await bridge.cells({row:0,rows:1,column:0,columns:2}),[[0],[2]]);
    assert.equal((await bridge.select({x:"x",y:["y"]})).graph.traces[0].y,"root.y");
    await bridge.open(selectedTable,undefined,{missing:["nan"]});
    assert.equal((await bridge.runCommand("y[0]")).log.join("").trim(),"10");
    bridge.dispose();
    await assert.rejects(bridge.svg(), /closed/);

    const clockSession=await createPlotBridge();
    t.after(()=>clockSession.dispose());
    const clockInput=(date)=>new Map([["raw",new File([
      "time,rate\n"+date+" 00:00:01,1\n"+date+" 00:00:02,2\n"
    ],"clock.csv")]]);
    await clockSession.runImport("source raw",clockInput("2025-01-01"));
    await clockSession.runImport('load "clock.csv" from=raw',clockInput("2025-01-01"));
    for(const line of ["graph fig1 width=60mm height=45mm","plot fig1 rate vs time","axis fig1 bottom time=calendar"])
      await clockSession.runCommand(line);
    await clockSession.runImport('load "clock.csv" from=raw replace=true',clockInput("2025-01-02"));
    const oldCalendar=await clockSession.history();
    await assert.rejects(clockSession.svg(),/E4005/);
    assert.equal(await clockSession.history(),oldCalendar);
    // The old table survives during staging only. A fit must use the
    // current table and the current procedure and command allocations.
    const limited = await createPlotBridge();
    t.after(() => limited.dispose());
    const procedure = (size) => new File(["//", "a".repeat(size - 2)], "comment.figf");
    const fitLine = () => limited.fit(
      { x: "x", y: "y", model: "line", range: [0, 3] },
      new AbortController().signal,
    );
    const small = new File(["x,y\n0,0\n1,2\n2,4\n3,6\n"], "small.csv");
    await limited.open(new File(["x,y\n", "1,2\n".repeat(5000)], "before.csv"));
    // 299,008 bytes left for the table and fit. Counting the old plot
    // after replacement would leave less than the 256 KiB fixed cost.
    await limited.replaceFunctions([procedure(3_905_658)]);
    await limited.open(small);
    assert.equal((await fitLine()).npts, 4);
    await limited.open(small);
    assert.equal((await fitLine()).npts, 4);
    await limited.replaceFunctions([]);
    await limited.replaceFunctions([procedure(3_906_200)]);
    await assert.rejects(fitLine(), /E5014.*memory budget/);
    await limited.replaceFunctions([]);
    await limited.replaceFunctions([procedure(3_905_658)]);
    assert.equal((await fitLine()).npts, 4);
    // A command also installs the source bytes in the project for saving.
    // Leave the same 299,008-byte window after both allocations.
    await limited.replaceFunctions([]);
    const active = Math.floor((2_000_000_000 - 4096 - 299008) / (512 + 1));
    await limited.replaceFunctions([procedure(active)]);
    const extra = new Map([["raw", new File(["a,b\n", "1,2\n".repeat(2500)], "extra.csv")]]);
    await limited.runImport("source raw", extra);
    assert.equal((await fitLine()).npts, 4);
    await limited.runImport('load "extra.csv" from=raw', extra);
    await assert.rejects(fitLine(), /E5014.*memory budget/);
    limited.dispose();

    workerFailure = true;
    const broken = await createPlotBridge();
    t.after(() => broken.dispose());
    await assert.rejects(broken.open(file), /Compute worker failed/);
  });
}
