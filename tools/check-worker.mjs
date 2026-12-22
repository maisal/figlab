// Run Vite's production bridge and compute worker on separate Node threads.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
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
    if (data.kind === "points") {
      assert.equal(transfer.length, 1);
      assert.equal(transfer[0], data.points);
    }
    parentPort.postMessage(data, transfer);
    if (data.kind === "points") assert.equal(data.points.byteLength, 0);
  };
  await import(workerData);
  parentPort.on("message", ({ data, name, lastModified }) => {
    // Node clones a File as a Blob. Restore the two File metadata fields.
    if (data.kind === "open") {
      data.file = new File([data.file], name, { lastModified });
      if (name === "unreadable.csv") {
        data.file.slice = () => {
          throw new Error("file is no longer available");
        };
      }
    }
    globalThis.onmessage({ data });
  });
} else {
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

    globalThis.Worker = class {
      constructor(url, options) {
        assert.equal(options.type, "module");
        this.thread = new Worker(new URL(import.meta.url), { workerData: url.href });
        this.thread.on("error", (error) => this.onerror(error));
        this.thread.on("message", (data) => {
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
            if (rejectTrace && data.operation.kind === "addTrace") {
              data.operation.graph = "missing";
            }
          } else if (data.kind === "points") {
            sizes.push(data.points.byteLength / 16);
            lastY = new Float64Array(data.points).at(-1);
          } else events.push(data.kind);
          this.onmessage({ data });
        });
      }
      postMessage(data) {
        if (workerFailure) {
          this.onerror({});
          return;
        }
        if (data.kind === "open") {
          assert.ok(data.file instanceof File);
          const { name, lastModified } = data.file;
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
              x: "root.time",
              y: "root.signal",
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
    await assert.rejects(bridge.open(new File(["x,y\n1,wrong\n"], "bad.csv")), {
      message: "E5007: cannot read or write 'bad.csv': invalid number in data row 1, column 2",
    });
    const graph = await bridge.open(file);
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
      assert.equal(view.getUint16(4, true), 1);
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
    for (const [name, bytes, message] of [
      ["duplicate.csv", "v,v\n1,2\n", "E3008: name exists"],
      ["reserved.csv", "v,if\n1,2\n", "E3004: reserved name"],
      ["case.csv", "v,V\n1,2\n", "E3003: case conflict"],
      [
        "short.csv",
        "t\n1\n",
        "E5007: cannot read or write 'short.csv': a line plot needs two numeric columns",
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
    assert.equal(queued[2].axes.left.label, "b");
    assert.notEqual(await bridge.svg(), svg);
    // The second slice includes the only nonzero y sample.
    const rows = "0,0\n".repeat(262144);
    await bridge.open(new File(["t,v\n", rows, "1,1\n"], "large.csv"));
    await bridge.draw(1, paint);
    assert.equal(sizes.at(-1), 2);
    assert.equal(lastY, 1);
    bridge.dispose();
    await assert.rejects(bridge.svg(), /closed/);
    workerFailure = true;
    const broken = await createPlotBridge();
    t.after(() => broken.dispose());
    await assert.rejects(broken.open(file), /Compute worker failed/);
  });
}
