// Exercise project changes in Chrome with production workers and synthetic data.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { chromium } from "playwright";
import { preview } from "vite";

const csv = "x,y,z\n1,2,8\n2,5,6\n3,7,3\n4,9,1\n";
const server = process.env.FIGLAB_URL
  ? undefined
  : await preview({ root: "web", preview: { host: "127.0.0.1", port: 0 } });
let browser;
try {
  browser = await chromium.launch({
    channel: process.env.BROWSER_CHANNEL || "chrome",
  });
  const page = await browser.newPage();
  page.setDefaultTimeout(12000);
  const errors = [];
  page.on("pageerror", (error) => {
    console.error(error);
    errors.push(error);
  });
  await page.goto(process.env.FIGLAB_URL ?? server.resolvedUrls.local[0]);
  const button = (name) => page.getByRole("button", { name, exact: true });
  const undo = button("Undo");
  const redo = button("Redo");
  const viewport = page.getByRole("region", { name: "Scroll data" });
  const cell = (row, column) =>
    viewport.locator(
      `[aria-rowindex="${row + 2}"] [role="cell"][aria-colindex="${column + 2}"]`,
    );
  const closeTable = async () => {
    await page.keyboard.press("Escape");
    await viewport.waitFor({ state: "hidden" });
  };
  const checkTable = async (expected) => {
    await button("Table").click();
    await cell(0, 1).waitFor();
    for (const [row, values] of expected.entries())
      for (const [column, value] of values.entries())
        assert.equal(await cell(row, column + 1).textContent(), String(value));
    await closeTable();
  };
  const checkStep = async (edited) => {
    await page
      .locator(".notice")
      .filter({
        hasText: edited ? "Redid the change." : "Undid the last change.",
      })
      .waitFor();
    assert.equal(await undo.isEnabled(), edited);
    assert.equal(await redo.isEnabled(), !edited);
    await page
      .getByLabel("Quick Plot columns")
      .getByText(edited ? "Max 16" : "Max 9", { exact: true })
      .waitFor();
    await checkTable(
      edited
        ? [
            [16, 2],
            [12, 4],
          ]
        : [
            [2, 8],
            [5, 6],
          ],
    );
  };
  await page.getByLabel("Data file", { exact: true }).setInputFiles({
    name: "series.csv",
    mimeType: "text/csv",
    buffer: Buffer.from(csv),
  });
  await page.getByRole("heading", { name: "series.csv" }).waitFor();
  assert.ok(await undo.isDisabled());
  assert.ok(await redo.isDisabled());

  // Paste two slices without using the system clipboard. Undo both in one step.
  await button("Table").click();
  await cell(0, 1).click();
  await viewport.evaluate((node) => {
    const clipboardData = new DataTransfer();
    clipboardData.setData("text/plain", "16\t2\n12\t4");
    node.dispatchEvent(
      new ClipboardEvent("paste", {
        clipboardData,
        bubbles: true,
        cancelable: true,
      }),
    );
  });
  await cell(1, 1).filter({ hasText: "12" }).waitFor();
  await closeTable();
  await undo.click();
  await checkStep(false);
  await redo.click();
  await checkStep(true);

  // Text widgets own their local undo, even when a project edit is pending.
  await button("Commands").click();
  const search = page.getByLabel("Search history");
  await search.pressSequentially("y");
  await search.press("ControlOrMeta+z");
  assert.equal(await search.inputValue(), "");
  const input = page.locator(".commands .cm-content");
  await input.pressSequentially("x");
  await input.press("ControlOrMeta+z");
  await input.locator(".cm-placeholder").waitFor();
  await button("Commands").click();
  assert.ok(await undo.isEnabled());
  assert.ok(await redo.isDisabled());

  await page.evaluate(() => document.activeElement.blur());
  await page.keyboard.press("ControlOrMeta+z");
  await checkStep(false);
  await page.screenshot({
    path: "target/screenshots/undo.png",
    fullPage: true,
  });
  await button("Commands").press("ControlOrMeta+Shift+z");
  await checkStep(true);

  if (server) {
    const manifest = JSON.parse(
      readFileSync("web/dist/.vite/manifest.json", "utf8"),
    );
    await checkBridge(page, manifest["src/bridge.ts"].file);
    await checkFitAndRepair(page, manifest["src/bridge.ts"].file);
  }
  assert.deepEqual(errors, []);
  console.log("Project Undo and Redo workflows passed");
} finally {
  await browser?.close();
  await server?.close();
}

// Cross a graph-only step and a data step in both directions. Compare each
// restored recording and figure to the originals before branching.
async function checkBridge(page, path) {
  const result = await page.evaluate(
    async ([path, csv]) => {
      const { createPlotBridge } = await import(
        new URL(path, document.baseURI)
      );
      const session = await createPlotBridge();
      const snapshot = async () => {
        // Draw without adding an export command to the recording.
        let figure;
        await session.draw(640, (frame) => {
          figure = Array.from(
            new Uint8Array(frame.buffer, frame.byteOffset, frame.byteLength),
          );
        });
        return {
          history: await session.history(),
          figure,
          cells: await session.tableCells([{ path: "root.y" }], 0, 2),
        };
      };
      try {
        const file = new File([csv], "series.csv");
        await session.open(file);
        await session.runCommand(
          "graph fig1 width=60mm height=45mm replace=true",
        );
        const quick = await session.travel("undo");
        if (quick.file !== file) throw new Error("Lost file");
        await session.runCommand("x[0] = 5");
        await session.runCommand('axis fig1 left label="Rate"');
        await session.runCommand("x[0] = 1");
        if ((await session.travel("undo")).graph)
          throw new Error("Invalid line is visible");
        await session.travel("undo");
        await session.travel("undo");
        const original = await snapshot();
        await session.runCommand("y[0] = 15");
        const edited = await snapshot();
        let rejected = false;
        try {
          await session.runCommand("y[99] = 45");
        } catch {
          rejected = true;
        }
        if (!rejected) throw new Error("Invalid assignment accepted");
        await session.applyView({
          bounds: [1, 4, 1, 16],
          hidden: ["z"],
          logX: false,
          logY: false,
        });
        const styled = await snapshot();
        const snapshots = [];
        for (const step of ["undo", "undo", "redo", "redo"]) {
          const { info } = await session.travel(step);
          const max = info.columns.find((c) => c.name === "y")?.max;
          if (max !== (snapshots.length === 1 ? 9 : 15))
            throw new Error("Stale Y maximum " + max);
          snapshots.push(await snapshot());
        }
        await session.travel("undo");
        await session.runCommand("y[1] = 11");
        return {
          original,
          edited,
          styled,
          snapshots,
          status: session.undoStatus(),
        };
      } finally {
        session.dispose();
      }
    },
    [path, csv],
  );
  const { original, edited, styled, snapshots, status } = result;
  assert.deepEqual(original.cells, [[2, 5]]);
  assert.deepEqual(edited.cells, [[15, 5]]);
  assert.notDeepEqual(original.figure, edited.figure);
  assert.notDeepEqual(edited.figure, styled.figure);
  assert.deepEqual(snapshots, [edited, original, edited, styled]);
  assert.ok(status.undo);
  assert.ok(!status.redo);
}

async function checkFitAndRepair(page, path) {
  const result = await page.evaluate(
    async ([path, csv]) => {
      const { createPlotBridge } = await import(
        new URL(path, document.baseURI)
      );
      const session = await createPlotBridge();
      try {
        await session.open(new File([csv], "series.csv"));
        const plain = await session.history();
        await session.select({ x: "y", y: [], bars: "histogram", bins: 3 });
        const histogram = await session.travel("undo");
        if (histogram.graph.axes.bars) throw new Error("Lines not restored");
        const again = await session.travel("redo");
        if (again.graph.axes.bars.kind !== "histogram")
          throw new Error("Lost histogram");
        await session.travel("undo");
        const options = { x: "x", y: "y", model: "line", range: [1, 4] };
        const signal = new AbortController().signal;
        await session.fit(options, signal);
        await session.fit({ ...options, range: [1, 3] }, signal);
        const fitted = await session.history();
        await session.travel("undo");
        const undone = await session.history();
        await session.travel("redo");
        const redone = await session.history();
        await session.open(new File(["category,y\nA,2\nB,3\n"], "bars.csv"));
        const before = await session.history();
        const invalid = await session.runCommand(
          'category = textcells(["\\N","\\N"])',
        );
        await session.runCommand(
          "graph fig1 width=60mm height=45mm replace=true",
        );
        if ((await session.travel("undo")).graph)
          throw new Error("Invalid bars are visible");
        const edit = await session.editTable({
          columns: [{ path: "root.category" }],
          row: 0,
          text: "Co",
        });
        const hidden = await session.travel("undo");
        const original = await session.travel("undo");
        const restored = await session.history();
        await session.travel("redo");
        const repaired = await session.travel("redo");
        await session.travel("undo");
        await session.travel("undo");
        await session.svg();
        if (session.undoStatus().redo)
          throw new Error("Redo would erase export");
        return {
          plain,
          fitted,
          undone,
          redone,
          before,
          restored,
          warning: invalid.warning,
          hidden: hidden.graph,
          original: original.graph?.axes.bars?.labels,
          edit: edit.graph?.axes.bars?.labels,
          repaired: repaired.graph?.axes.bars?.labels,
        };
      } finally {
        session.dispose();
      }
    },
    [path, csv],
  );
  assert.notEqual(result.fitted, result.plain);
  assert.equal(result.undone, result.plain);
  assert.equal(result.redone, result.fitted);
  assert.ok(result.warning);
  assert.equal(result.hidden, undefined);
  assert.equal(result.before, result.restored);
  assert.deepEqual(result.original, ["A", "B"]);
  assert.deepEqual(result.edit, ["Co"]);
  assert.deepEqual(result.repaired, result.edit);
}
