// Use the native folder fixture, production workers and real Chrome File
// handles. Substitute only the OS picker. Each test gets a private origin.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
  utimesSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright";
import { preview } from "vite";
import {
  checkTable,
  checkMatrix,
  replayTable,
  checkEditedOrder,
} from "./table.mjs";

const fixture = JSON.parse(
  execFileSync(
    join(
      process.env.CARGO_TARGET_DIR || "target",
      "release/examples/project_native",
    ),
    { encoding: "utf8" },
  ),
);
const server = process.env.FIGLAB_URL
  ? undefined
  : await preview({ root: "web", preview: { host: "127.0.0.1", port: 0 } });
let browser;
try {
  browser = await chromium.launch({
    channel: process.env.BROWSER_CHANNEL || "chrome",
  });
  const page = await browser.newPage();
  const projects = [];
  page.on("request", (request) => {
    if (/projects_bg-.*\.wasm$/.test(request.url()))
      projects.push(request.url());
  });
  page.setDefaultTimeout(10000);
  page.on("pageerror", (error) => console.error(error));
  await page.addInitScript(() => {
    window.showDirectoryPicker = () => window.testPick();
  });
  await page.goto(process.env.FIGLAB_URL ?? server.resolvedUrls.local[0]);
  await page.evaluate(async (files) => {
    const root = await navigator.storage.getDirectory();
    window.dir = (name) => root.getDirectoryHandle(name, { create: true });
    window.projectFile = async (name, path, bytes) => {
      let dir = await window.dir(name);
      const parts = path.split("/");
      const leaf = parts.pop();
      for (const part of parts)
        dir = await dir.getDirectoryHandle(part, { create: !!bytes });
      const handle = await dir.getFileHandle(leaf, { create: !!bytes });
      if (bytes) {
        const out = await handle.createWritable();
        await out.write(new Uint8Array(bytes));
        await out.close();
      }
      return handle.getFile();
    };
    window.testPick = async () => {
      if (window.pick === "cancel" || window.pick === "denied")
        throw new DOMException(
          "Folder " + window.pick,
          window.pick === "cancel" ? "AbortError" : "NotAllowedError",
        );
      return window.dir(window.pick);
    };
    for (const [path, bytes] of Object.entries(files))
      await window.projectFile("fixture", path, bytes);
  }, fixture);
  const button = (name) => page.getByRole("button", { name, exact: true });
  const status = page.locator(".notice");
  const command = async (action, folder, expected) => {
    await page.evaluate((name) => {
      window.pick = name;
    }, folder);
    await button("Project").click();
    await button(action).click();
    await button("Project").filter({ visible: true }).waitFor();
    await page.waitForFunction(
      () => !document.querySelector("button[aria-haspopup].help:disabled"),
    );
    const message = await status.innerText();
    assert.match(message, expected);
  };
  const read = (folder, path) =>
    page.evaluate(
      async ([folder, path]) => {
        const file = await window.projectFile(folder, path);
        return Array.from(new Uint8Array(await file.arrayBuffer()));
      },
      [folder, path],
    );
  const text = async (folder, path) =>
    Buffer.from(await read(folder, path)).toString();
  await page
    .locator('input[type="file"]')
    .first()
    .setInputFiles({
      name: "pulse.csv",
      mimeType: "text/csv",
      buffer: Buffer.from("x,y,z\n1,2,3\n2,3,5\n3,5,8\n"),
    });
  await button("Save SVG").waitFor();
  // A fresh table reads the original samples, even on a machine that
  // cannot keep two full-size copies of a large import.
  await button("Table").click();
  const table = page.getByRole("region", { name: "Scroll data" });
  await table.getByRole("cell", { name: "8", exact: true }).waitFor();
  await page.keyboard.press("Escape");
  await table.waitFor({ state: "hidden" });
  assert.equal(projects.length, 0);
  await command("Save project", "cancel", /stay on this device/);
  await command("Save project", "denied", /Folder denied/);
  await command("Save project", "fixture", /empty folder/);
  await command("Save project", "fresh", /Saved fresh .*revision 1/);
  assert.equal(projects.length, 1);
  const history = await text("fresh", "history.figc");
  assert.match(history, /source raw\nload "pulse.csv"/);
  assert.match(history, /plot fig1 root.y vs root.x/);
  const header = await text("fresh", "manifest.json");
  await command("Save project", "fresh", /revision 1/);
  assert.equal(await text("fresh", "manifest.json"), header);

  await page.evaluate(() =>
    window.projectFile("source", "pulse.csv", [1, 2, 3]),
  );
  await command("Connect source raw", "source", /Source file changed/);
  const before = await page.evaluate(
    async () => (await window.projectFile("fresh", "data/x.npy")).lastModified,
  );
  await page.getByRole("checkbox", { name: "Y series z", exact: true }).click();
  await command("Save as", "fixture", /empty folder/);
  await command("Save project", "fresh", /revision 2/);
  const revised = await text("fresh", "history.figc");
  assert.ok(revised.startsWith(history));
  assert.equal(revised.match(/graph fig1 /g)?.length, 2);
  await command("Save project", "fresh", /revision 2/);
  assert.equal(await text("fresh", "history.figc"), revised);
  const after = await page.evaluate(
    async () => (await window.projectFile("fresh", "data/x.npy")).lastModified,
  );
  assert.equal(after, before);
  await command("Open project", "fresh", /revision 2/);
  assert.ok(
    !(await page
      .getByRole("checkbox", { name: "Y series z", exact: true })
      .isChecked()),
  );
  // A foreign edit must not be overwritten.
  await page.evaluate(() => window.projectFile("fresh", "history.figc", [97]));
  await command("Save project", "fresh", /changed on disk/);
  assert.equal(await text("fresh", "history.figc"), "a");
  await command("Open project", "fresh", /history/);
  await button("Save SVG").waitFor();

  await command("Open project", "fixture", /Opened fixture/);
  await button("Save SVG").waitFor();
  assert.equal(await page.getByLabel("Fit series").inputValue(), "signal");
  await checkMatrix(page);
  await command("Save as", "copy", /Saved copy/);
  for (const [path, bytes] of Object.entries(fixture)) {
    if (path !== "manifest.json")
      assert.deepEqual(await read("copy", path), bytes, path);
  }
  // Simulate loss of the writer between a graph write and manifest close.
  await page.evaluate(async (bytes) => {
    await window.projectFile(
      "fixture",
      ".figlab-save/1/graphs/fig1.json",
      bytes,
    );
    await window.projectFile("fixture", "graphs/fig1.json", [1]);
  }, fixture["graphs/fig1.json"]);
  await command("Open project", "fixture", /Recovered project/);
  await command("Save project", "fixture", /Pending recovery/);
  await command("Save as", "recovered", /Saved recovered/);
  assert.deepEqual(
    await read("recovered", "graphs/fig1.json"),
    fixture["graphs/fig1.json"],
  );
  await button("Help").click();
  const search = page.getByRole("searchbox");
  await search.fill("scale");
  await search.press("Enter");
  await page.getByText("A scale.", { exact: false }).first().waitFor();
  await page.keyboard.press("Escape");

  // Data is read in more than one codec chunk. Compare the whole NumPy file.
  for (const [name, data] of [
    [
      "long",
      "x,y\n" +
        Array.from({ length: 20000 }, (_, i) => i + "," + i + "\n").join(""),
    ],
    ["bars", "category,reading\nA,3\nB,4\nA,5\n"],
    ["dates", "time,rate\n2025-01-01 00:00:00,1\n2025-01-01 00:01:00,2\n"],
  ]) {
    await page
      .locator('input[type="file"]')
      .first()
      .setInputFiles({
        name: name + ".csv",
        mimeType: "text/csv",
        buffer: Buffer.from(data),
      });
    await page
      .getByRole("heading", { name: name + ".csv", exact: true })
      .waitFor();
    await command("Save project", name, /Saved/);
    await command("Open project", name, /Opened/);
    await button("Save SVG").waitFor();
    await command("Save as", name + "-copy", /Saved/);
    const graph = JSON.parse(await text(name, "graphs/fig1.json"));
    if (name === "dates") assert.ok(graph.axes.xTimeOrigin);
    if (name === "bars") {
      assert.ok(graph.axes.bars);
      await checkEditedOrder(page);
      assert.match(await text(name, "history.figc"), /order=\["A", "B"\]/);
    }
    if (name === "long")
      assert.deepEqual(
        await read("long", "data/x.npy"),
        await read("long-copy", "data/x.npy"),
      );
  }
  if (server) {
    const manifest = JSON.parse(
      readFileSync("web/dist/.vite/manifest.json", "utf8"),
    );
    const csv = "x,y\n0,2\n1,5\n2,8\n3,11\n4,20\n";
    const replay = await page.evaluate(
      async ([path, csv]) => {
        const { createPlotBridge } = await import(
          new URL(path, document.baseURI)
        );
        const bridge = await createPlotBridge();
        const clean = await createPlotBridge();
        const file = new File([csv], "pulse.csv", { lastModified: 1000 });
        const dir = await window.dir("recorded");
        const attempt = async (task) => {
          try {
            await task();
          } catch {
            return;
          }
          throw new Error("Expected rejection");
        };
        try {
          await bridge.open(file);
          await bridge.runCommand("x[0]");
          const options = { x: "x", y: "y", model: "line", range: [0, 4] };
          const signal = new AbortController().signal;
          await bridge.fit(options, signal);
          await bridge.fit(
            { ...options, range: [0, 3], initial: [1, 2] },
            signal,
          );
          await bridge.fit({ ...options, preview: true }, signal);
          const pending = await bridge.history();
          await attempt(() => bridge.fit(options, AbortSignal.abort()));
          await attempt(() =>
            bridge.fit({ ...options, range: [1, 1] }, signal),
          );
          await attempt(() => bridge.select({ x: "x", y: ["missing"] }));
          await attempt(() => bridge.runCommand("missing"));
          await attempt(() =>
            bridge.svg(undefined, () => {
              throw new Error("cancelled");
            }),
          );
          await bridge.draw(480, () => {}, {
            bounds: [0, 3, 1, 12],
            hidden: [],
            logX: false,
            logY: false,
          });
          if ((await bridge.history()) !== pending)
            throw new Error("Failed or temporary change was recorded");
          await bridge.applyView({
            bounds: [0, 4, 0, 21],
            hidden: [],
            logX: false,
            logY: false,
          });
          const first = await bridge.svg();
          await bridge.fit(options, signal);
          const last = await bridge.svg();
          const history = await bridge.history();
          await attempt(async () =>
            bridge.project({
              action: "save",
              dir: await window.dir("fixture"),
            }),
          );
          await bridge.project({ action: "save", dir });
          const restored = await bridge.project({ action: "open", dir });
          if ((await bridge.svg()) !== last)
            throw new Error("Reopened fit changed");
          const outputs = [];
          const raw = new Map([["raw", file]]);
          for (const line of history.trim().split("\n")) {
            if (!line.trim() || line.trim().startsWith("//")) continue;
            const reply = await clean.runCommand(line, raw);
            if (reply.svg) outputs.push(reply.svg);
          }
          const copied = await window.dir("replayed");
          await clean.project({ action: "save", dir: copied });
          const again = await clean.project({ action: "open", dir: copied });
          await bridge.clearFit();
          if ((await bridge.svg()) === last)
            throw new Error("Fit was not cleared");
          return {
            history,
            first,
            last,
            outputs,
            graph: restored.plot.graph,
            replayed: again.plot.graph,
          };
        } finally {
          bridge.dispose();
          clean.dispose();
        }
      },
      [manifest["src/bridge.ts"].file, csv],
    );
    assert.equal(await text("recorded", "history.figc"), replay.history);
    assert.match(replay.history, /x\[0\]\nfit .*range=0\.\.3/);
    assert.equal(replay.history.match(/^fit /gm)?.length, 2);
    assert.match(replay.history, /\/\/ root\.fit1 line npts=4/);
    assert.match(replay.history, /into=root\.fit1 replace=true/);
    assert.notEqual(replay.first, replay.last);
    assert.deepEqual(replay.outputs, [replay.first, replay.last]);
    assert.deepEqual(replay.graph, replay.replayed);
    for (const path of [
      "data/x.npy",
      "data/y.npy",
      "data/x.json",
      "data/y.json",
      "data/fit1/_folder.json",
      "data/fit1/err/_folder.json",
      "data/fit1/covar.npy",
      "data/fit1/curve.npy",
      "data/fit1/resid.npy",
    ]) {
      assert.deepEqual(
        await read("recorded", path),
        await read("replayed", path),
        path,
      );
    }
    const scratch = mkdtempSync(join(tmpdir(), "figlab-history-"));
    try {
      mkdirSync(join(scratch, "raw"));
      const file = join(scratch, "raw/pulse.csv");
      writeFileSync(file, csv);
      utimesSync(file, 1, 1);
      const script = join(scratch, "history.figc");
      writeFileSync(script, replay.history);
      execFileSync(
        join(process.env.CARGO_TARGET_DIR || "target", "release/figlab"),
        ["run", script, "--project", scratch],
      );
      assert.equal(
        readFileSync(join(scratch, "fig1.svg"), "utf8"),
        replay.last,
      );
    } finally {
      rmSync(scratch, { recursive: true, force: true });
    }
    const bars = await page.evaluate(async (path) => {
      const { createPlotBridge } = await import(
        new URL(path, document.baseURI)
      );
      const bridge = await createPlotBridge();
      const clean = await createPlotBridge();
      const data = "sample,x,y\na,0,2\nb,1,5\na,2,8\nc,3,11\nb,4,20\n";
      const file = new File([data], "grouped.csv", { lastModified: 1000 });
      const raw = new Map([["raw", file]]);
      try {
        await bridge.open(file);
        const expected = [];
        for (const selection of [
          { x: "sample", y: ["x", "y"], bars: "group", order: "name" },
          { x: "sample", y: ["x", "y"], bars: "stack", order: ["c", "b", "a"] },
          { x: "sample", y: [], bars: "count", order: "value" },
          { x: "x", y: [], bars: "histogram", bins: 3 },
        ]) {
          const { graph } = await bridge.select(selection);
          const svg = await bridge.svg();
          expected.push({ graph, svg });
        }
        const actual = [];
        for (const line of (await bridge.history()).trim().split("\n")) {
          const { graph, svg } = await clean.runCommand(line, raw);
          if (svg) actual.push({ graph, svg });
        }
        return { expected, actual };
      } finally {
        bridge.dispose();
        clean.dispose();
      }
    }, manifest["src/bridge.ts"].file);
    assert.equal(bars.actual.length, 4);
    for (const [i, entry] of bars.expected.entries()) {
      assert.deepEqual(bars.actual[i].graph, entry.graph);
      assert.equal(bars.actual[i].svg, entry.svg);
    }

    const dates = await page.evaluate(async (path) => {
      const { createPlotBridge } = await import(
        new URL(path, document.baseURI)
      );
      const bridge = await createPlotBridge();
      const clean = await createPlotBridge();
      const file = new File(
        [
          "time,reading,reading\n2025-01-01 23:59:59,1,2\n2025-01-02 00:00:00,3,4\n2025-01-02 00:00:01,5,6\n",
        ],
        "dates.csv",
      );
      try {
        const start = await bridge.open(file);
        const before = await bridge.svg();
        const view = {
          logX: false,
          logY: false,
          bounds: null,
          hidden: [start.graph.traces[1].id],
        };
        await bridge.draw(400, () => {}, view);
        const defined = await bridge.svg();
        const applied = await bridge.applyView(view);
        const shown = await bridge.svg();
        const history = await bridge.history();
        const actual = [];
        let graph;
        for (const line of history.trim().split("\n")) {
          const reply = await clean.runCommand(line, new Map([["raw", file]]));
          if (reply.svg) {
            graph = reply.graph;
            actual.push(reply.svg);
          }
        }
        return { before, defined, shown, history, actual, applied, graph };
      } finally {
        bridge.dispose();
        clean.dispose();
      }
    }, manifest["src/bridge.ts"].file);
    assert.equal(dates.before, dates.defined);
    assert.notEqual(dates.shown, dates.defined);
    assert.equal(dates.history.match(/^axis .* both /gm).length, 1);
    assert.deepEqual(dates.actual, [dates.before, dates.defined, dates.shown]);
    assert.deepEqual(dates.applied, dates.graph);

    const removed = await page.evaluate(async (path) => {
      const { createPlotBridge } = await import(
        new URL(path, document.baseURI)
      );
      const bridge = await createPlotBridge();
      const dir = await window.dir("functions");
      try {
        await bridge.open(new File(["x,y\n1,2\n2,4\n"], "step.csv"));
        await bridge.replaceFunctions([
          new File(["fn twice(x) = 2*x\n"], "twice.figf"),
        ]);
        await bridge.project({ action: "save", dir });
        const before = await bridge.project({ action: "open", dir });
        await bridge.replaceFunctions([]);
        await bridge.project({ action: "save", dir });
        const after = await bridge.project({ action: "open", dir });
        return [
          before.revision,
          before.functions.length,
          after.revision,
          after.functions.length,
        ];
      } finally {
        bridge.dispose();
      }
    }, manifest["src/bridge.ts"].file);
    assert.deepEqual(removed, [1, 1, 2, 0]);
    await assert.rejects(
      read("functions", "procedures/twice.figf"),
      /NotFoundError/,
    );

    const correction = await page.evaluate(async (path) => {
      const { createPlotBridge } = await import(
        new URL(path, document.baseURI)
      );
      const bridge = await createPlotBridge();
      const file = new File(["x,y\n0,1\n1,3\n2,5\n"], "reading.csv");
      const dir = await window.dir("corrected");
      try {
        await bridge.open(file);
        await bridge.project({ action: "save", dir });
        await bridge.open(file, undefined, { missing: [], comment: "" });
        const before = await bridge.history();
        try {
          await bridge.open(file, undefined, { names: ["A", "a"] });
        } catch {}
        if ((await bridge.history()) !== before)
          throw new Error("Invalid correction changed history");
        const plot = await bridge.open(file, undefined, {
          names: ["time1", "rate"],
        });
        await bridge.project({ action: "save", dir });
        await bridge.project({ action: "open", dir });
        return {
          history: await bridge.history(),
          x: plot.graph.traces[0].x,
          svg: await bridge.svg(),
        };
      } finally {
        bridge.dispose();
      }
    }, manifest["src/bridge.ts"].file);
    assert.equal(correction.x, "root.scan1.time1");
    assert.match(correction.history, /^cd root\.scan1$/m);
    assert.match(
      correction.history,
      /comment="" missing=\[\].*into=root replace=true/,
    );
    assert.equal(correction.history.match(/^source raw/gm)?.length, 1);
    assert.match(
      correction.history,
      /names=\[time1, rate\] into=root\.scan1\n/,
    );
    assert.deepEqual(
      await read("corrected", "data/x.npy"),
      await read("corrected", "data/scan1/time1.npy"),
    );
    assert.match(correction.svg, /rate/);

    const result = await page.evaluate(async (path) => {
      const { createPlotBridge } = await import(
        new URL(path, document.baseURI)
      );
      const bridge = await createPlotBridge();
      try {
        const bytes = new TextEncoder().encode("x,y\n1,3\n2,7\n");
        const input = await window.projectFile("raw", "first.csv", bytes);
        const second = await window.projectFile("other", "second.csv", bytes);
        const dir = await window.dir("scripted");
        await bridge.open(input);
        await bridge.runImport(
          'load "first.csv" from=raw into=root.again',
          new Map(),
        );
        const other = new Map([["other", second]]);
        await bridge.runImport("source other", other);
        const sameName = new Map([
          ["other", new File([bytes], "first.csv", { lastModified: 50 })],
        ]);
        const extra = 'load "first.csv" from=other names=[z,zz] into=root';
        await bridge.runImport(extra, sameName);
        await bridge.runImport(extra + " replace=true", sameName);
        await bridge.runImport(
          'load "second.csv" from=other into=root.second',
          other,
        );
        await bridge.project({ action: "save", dir });
        await bridge.project({ action: "open", dir });
        const load = 'load "first.csv" from=raw into=root.third';
        let error;
        try {
          await bridge.runImport(load, new Map());
        } catch (e) {
          error = e.message;
        }
        await bridge.project({
          action: "bind",
          dir: await window.dir("raw"),
          name: "raw",
        });
        const names = await bridge.runImport(load, new Map());
        const replace =
          'load "second.csv" from=other into=root.second replace=true';
        await bridge.runImport(
          replace,
          new Map([["other", new File(["x,y\nA,3\nB,7\n"], "second.csv")]]),
        );
        await bridge.project({ action: "save", dir });
        await bridge.project({ action: "open", dir });
        await window.projectFile("scripted", "data/second/x.meta.json");
        await bridge.runImport(replace, other);
        await bridge.project({ action: "save", dir });
        await bridge.project({ action: "open", dir });
        await bridge.project({ action: "open", dir: await window.dir("copy") });
        await bridge.select({
          x: "labels",
          y: ["signal"],
          bars: "group",
          order: "data",
        });
        const grouped = await window.dir("multiline");
        await bridge.project({ action: "save", dir: grouped });
        await bridge.project({ action: "open", dir: grouped });
        await bridge.select({
          x: "labels",
          y: ["signal"],
          bars: "group",
          order: ["B\nC", ""],
        });
        await bridge.project({ action: "save", dir: grouped });
        await bridge.project({ action: "open", dir: grouped });
        return { names, error };
      } finally {
        bridge.dispose();
      }
    }, manifest["src/bridge.ts"].file);
    assert.match(result.error, /E5007/);
    assert.match(await text("multiline", "history.figc"), /order=data/);
    assert.ok(
      (await text("multiline", "history.figc")).includes(
        'order=[textcells(["B\\nC"])[0], ""]',
      ),
    );
    assert.deepEqual(
      JSON.parse(await text("multiline", "graphs/fig1.json")).axes.bars.labels,
      ["B\nC", ""],
    );
    await assert.rejects(
      read("scripted", "data/second/x.meta.json"),
      /NotFoundError/,
    );
    for (const folder of ["again", "second", "third"]) {
      assert.ok(result.names.includes("root." + folder + ".x"));
      assert.deepEqual(
        await read("scripted", "data/" + folder + "/x.npy"),
        await read("scripted", "data/x.npy"),
      );
    }
    assert.match(await text("scripted", "history.figc"), /into=root.third/);
  }
  await checkTable(page);
  await command("Save project", "edited", /Saved edited/);
  const edited = await text("edited", "history.figc");
  assert.match(edited, /root\.y\[0\] = -0/);
  assert.doesNotMatch(edited, /bad|1\.1/);
  assert.match(edited, /array root\.column1 = /);
  if (server) {
    const manifest = JSON.parse(
      readFileSync("web/dist/.vite/manifest.json", "utf8"),
    );
    await replayTable(page, manifest["src/bridge.ts"].file, edited);
  }
  console.log("Chrome project folder round trip passed");
} finally {
  await browser?.close();
  await server?.close();
}
