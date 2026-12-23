// Compare Chrome recordings with a fresh browser session and the native CLI.
// Each prefix gets a separate output folder because exports can reuse a name.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright";
import { preview } from "vite";

const datasets = {
  bars: "sample,x,y\na,0,2\nb,1,5\na,2,8\nc,3,11\nb,4,20\n",
  dates:
    "time,reading,reading\n2025-01-01 23:59:59,1,2\n2025-01-02 00:00:00,3,4\n2025-01-02 00:00:01,5,6\n",
  fit: "x,y,s\n0,2,1\n1,5,1\n2,8,1\n3,11,1\n4,20,1\n",
  correction: "x,rate,/s,rate,/s\n1,2,3,4,5\n2,4,6,8,-1\n3,6,9,12,15\n",
  commands: null,
};
const cli = join(process.env.CARGO_TARGET_DIR || "target", "release/figlab");
const manifest = JSON.parse(
  readFileSync("web/dist/.vite/manifest.json", "utf8"),
);
const server = await preview({
  root: "web",
  preview: { host: "127.0.0.1", port: 0 },
});
let browser;
try {
  browser = await chromium.launch({
    channel: process.env.BROWSER_CHANNEL || "chrome",
  });
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error));
  await page.goto(server.resolvedUrls.local[0]);
  const { version } = JSON.parse(readFileSync("package.json", "utf8"));
  await page.getByRole("button", { name: "About", exact: true }).click();
  await page
    .getByRole("dialog", { name: "About figlab" })
    .getByText("Version " + version, { exact: true })
    .waitFor();
  await page.keyboard.press("Escape");
  for (const [name, csv] of Object.entries(datasets)) {
    const records = await page.evaluate(record, {
      path: manifest["src/bridge.ts"].file,
      name,
      csv,
    });
    if (name === "fit") {
      const { paths } = records.at(-1).saved;
      for (const field of [
        "a",
        "b",
        "npts",
        "chisq",
        "err.a",
        "err.b",
        "covar",
        "curve",
        "resid",
      ])
        assert.ok(
          paths.includes("root.fit1." + field),
          "Missing fit field " + field,
        );
    }
    if (name === "correction") assert.match(records.at(-1).text, /\n    \S/u);
    if (name === "commands") {
      const [paste, branch] = records.filter((entry) => entry.saved);
      const labels = ["A", 'B "blue"', "", "D"];
      assert.deepEqual(paste.saved.cells, [
        [-0, 7, null, 4],
        [0, 8, 9, 0],
        labels,
      ]);
      assert.deepEqual(branch.saved.cells, [
        [-0, 11, 3, 4],
        [0, 0, 0, 0],
        labels,
      ]);
      assert.doesNotMatch(branch.text, /root\.grid\[/u);
    }
    for (const [i, entry] of records.entries()) {
      const label = name + " export " + String(i + 1);
      if (entry.saved) {
        assert.deepEqual(
          entry.replayed,
          entry.saved,
          label + " browser replay",
        );
        assert.equal(entry.saved.svg, entry.svg, label + " reopened SVG");
      }
      verifyNative(label, entry, name, csv);
    }
    console.log(name, records.length, "SVG exports matched");
  }
  assert.deepEqual(errors, []);
} finally {
  await browser?.close();
  await server.close();
}

function verifyNative(label, { text, svg, saved }, name, csv) {
  const dir = mkdtempSync(join(tmpdir(), "figlab-replay-"));
  const script = join(dir, "history.figc");
  const run = (...args) => execFileSync(cli, args, { encoding: "utf8" });
  try {
    if (csv) {
      mkdirSync(join(dir, "raw"));
      const source = join(dir, "raw", name + ".csv");
      writeFileSync(source, csv);
      utimesSync(source, 1, 1);
    }
    writeFileSync(script, text);
    run("fmt", script, "--check");
    run("check", script, "--project", dir);
    const logs = run("run", script, "--project", dir, "--dry-run");
    assert.deepEqual(
      readdirSync(dir).sort(),
      csv ? ["history.figc", "raw"] : ["history.figc"],
      label + " dry run",
    );
    assert.equal(
      run("run", script, "--project", dir),
      logs,
      label + " CLI output",
    );
    assert.deepEqual(
      readFileSync(join(dir, "fig1.svg")),
      Buffer.from(svg),
      label + " CLI SVG",
    );
    if (saved) {
      const audit = join(dir, "values.figc");
      writeFileSync(audit, text + "\n" + saved.paths.join("\n") + "\n");
      const values = run("run", audit, "--project", dir, "--dry-run");
      assert.equal(values, logs + saved.values, label + " CLI values");
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

// This function runs entirely inside the browser. Reopen in a second session
// to leave the original session's Undo stack intact across saves.
async function record({ path, name, csv }) {
  const { createPlotBridge } = await import(new URL(path, document.baseURI));
  const source = csv && new File([csv], name + ".csv", { lastModified: 1000 });
  const root = await navigator.storage.getDirectory();
  const dir = await root.getDirectoryHandle(name, { create: true });
  const session = await createPlotBridge();
  const records = [];
  const capture = async (fit) => {
    const svg = await session.svg(fit);
    const text = await session.history();
    records.push({ text, svg });
    return svg;
  };
  const inspect = async (bridge, graph) => {
    const svg = await bridge.svg();
    const { index } = await bridge.editor();
    const paths = index.entries
      .filter((e) => e.kind === "array" || e.kind === "variable")
      .map((e) => e.path);
    let values = "";
    for (const key of paths)
      for (const line of (await bridge.runCommand(key)).log)
        values += line + "\n";
    const cells =
      name === "commands"
        ? await bridge.tableCells(
            [
              { path: "root.y" },
              { path: "root.grid", index: 1 },
              { path: "root.tag" },
            ],
            0,
            4,
          )
        : undefined;
    return { graph, svg, index, paths, values, cells };
  };
  // Check the sidecars as well as the numeric and text payloads. Printed
  // values alone would miss changes to units, source labels or signed zero.
  const dataFiles = async (project) => {
    const files = {};
    const walk = async (folder, path) => {
      for await (const [key, handle] of folder.entries()) {
        if (handle.kind === "directory") await walk(handle, path + key + "/");
        else {
          const file = await handle.getFile();
          files[path + key] = key.endsWith(".json")
            ? await file.text()
            : Array.from(new Uint8Array(await file.arrayBuffer()));
        }
      }
    };
    await walk(await project.getDirectoryHandle("data"), "");
    return files;
  };
  const save = async () => {
    const entry = records.at(-1);
    await session.project({ action: "save", dir });
    const handle = await dir.getFileHandle("history.figc");
    const text = await (await handle.getFile()).text();
    if (text !== entry.text)
      throw new Error(name + " saved a different history");
    const restored = await createPlotBridge();
    const clean = await createPlotBridge();
    try {
      const opened = await restored.project({ action: "open", dir });
      if ((await restored.history()) !== text)
        throw new Error(name + " reopened a different history");
      entry.saved = await inspect(restored, opened.plot.graph);
      entry.saved.files = await dataFiles(dir);
      const exports = records.filter((r) => text.startsWith(r.text));
      const grants = new Map(source ? [["raw", source]] : []);
      let graph;
      // Canonical history starts each statement in column one. Keep
      // continuation lines with the command that owns them.
      for (const command of text.trim().split(/\n(?=\S)/u)) {
        if (command.startsWith("//")) continue;
        const reply = await clean.runCommand(command, grants);
        graph = reply.graph;
        if (reply.svg !== undefined && reply.svg !== exports.shift()?.svg)
          throw new Error(name + " replayed a different SVG");
      }
      if (exports.length) throw new Error(name + " skipped an export");
      const fresh = await root.getDirectoryHandle(
        name + "-copy-" + records.length,
        { create: true },
      );
      await clean.project({ action: "save", dir: fresh });
      entry.replayed = await inspect(clean, graph);
      entry.replayed.files = await dataFiles(fresh);
    } finally {
      restored.dispose();
      clean.dispose();
    }
  };

  try {
    const first = source && (await session.open(source));
    if (name === "bars") {
      for (const selection of [
        { x: "sample", y: ["x", "y"], bars: "group", order: "name" },
        { x: "sample", y: ["x", "y"], bars: "stack", order: ["c", "b", "a"] },
        { x: "sample", y: [], bars: "count", order: "value" },
        { x: "x", y: [], bars: "histogram", bins: 3 },
      ]) {
        await session.select(selection);
        await capture();
      }
    } else if (name === "dates") {
      const view = {
        bounds: null,
        hidden: [first.graph.traces[1].id],
        logX: false,
        logY: false,
      };
      await session.draw(400, () => {}, view);
      await capture();
      await session.applyView(view);
      await capture();
      await session.select({ ...first.selection, elapsed: true });
      await capture();
    } else if (name === "fit") {
      const options = {
        model: "line",
        x: "x",
        y: "y",
        range: [0, 3],
        sigma: "s",
        initial: [1, 2],
      };
      const signal = new AbortController().signal;
      await session.fit(options, signal);
      await capture();
      const draft = await session.fit({ ...options, preview: true }, signal);
      await capture({ ...draft, series: "y" });
      await session.fit({ ...options, range: [0, 4] }, signal);
      await capture();
    } else if (name === "correction") {
      await capture();
      await session.open(source, undefined, {
        header: 1,
        skip: 0,
        sep: "comma",
        decimal: "point",
        comment: "",
        encoding: "utf8",
        missing: ["-1"],
      });
      await capture();
      await session.open(source, undefined, {
        names: ["colx", "coly", "colz", "read1", "read2"],
      });
      await session.runCommand("coly[0]");
      await capture();
    } else {
      for (const command of [
        "array x = [0, 1, 2, 3]",
        "array y = [1, 2, 3, 4]",
        "array grid = zeros(2, 4)",
        "y[0] = -0",
        "graph fig1 width=60mm height=45mm",
        "plot fig1 y vs x color=black",
      ])
        await session.runCommand(command);
      await session.editTable({
        row: 0,
        columns: [],
        name: "tag",
        text: 'A\n"B ""blue"""\n""\nD',
      });
      const original = await capture();
      const columns = [{ path: "root.y" }, { path: "root.grid", index: 1 }];
      await session.editTable({ row: 1, columns, text: "7\t8\n\t9" });
      const pasted = await capture();
      await session.travel("undo");
      // A recorded export starts a new branch. Inspect without recording
      // until we have tested Redo, then export the next Undo below.
      const cells = await session.tableCells(columns, 1, 2);
      if (JSON.stringify(cells) !== "[[2,3],[0,0]]")
        throw new Error("Undo did not restore the cells");
      await session.travel("redo");
      if ((await capture()) !== pasted)
        throw new Error("Redo did not restore the paste");
      await save();

      // A save keeps Undo available. Replace the saved paste with a new
      // edit and a persistent view, then save to the same folder again.
      await session.travel("undo");
      if ((await capture()) !== original)
        throw new Error("Undo after saving did not restore the plot");
      await session.runCommand("y[1] = 11");
      if (session.undoStatus().redo)
        throw new Error("Redo survived a new branch");
      await session.applyView({
        bounds: [0, 3, 0, 12],
        hidden: [],
        logX: false,
        logY: false,
      });
      await capture();
    }
    await save();
    return records;
  } finally {
    session.dispose();
  }
}
