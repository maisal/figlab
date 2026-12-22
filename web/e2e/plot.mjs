import { checkFit } from "./fit.mjs";
import { checkHelp, checkReference } from "./reference.mjs";
// Run against the production build or a deployed copy. All data stays local.
import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import { chromium, firefox, webkit } from "playwright";
import { preview } from "vite";
import { checkBars } from "./bars.mjs";

const server = process.env.FIGLAB_URL
  ? undefined
  : await preview({ root: "web", preview: { host: "127.0.0.1", port: 0 } });
const url = process.env.FIGLAB_URL ?? server.resolvedUrls.local[0];
const browserType = { chromium, firefox, webkit }[
  process.env.BROWSER_NAME ?? "chromium"
];
let browser;
try {
  browser = await browserType.launch({
    channel: process.env.BROWSER_CHANNEL || undefined,
  });
  const page = await browser.newPage({
    viewport: { width: 1200, height: 820 },
  });
  const failures = [];
  page.on("pageerror", (error) => failures.push(error.message));
  page.on("response", (response) => {
    if (response.status() >= 400) failures.push(response.url());
  });
  page.on("request", (request) => {
    if (!["GET", "HEAD"].includes(request.method()))
      failures.push(request.method() + " " + request.url());
  });
  await page.addInitScript(() => {
    const post = Worker.prototype.postMessage;
    window.screens = [];
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: {
        writeText: async (text) => {
          window.copied = text;
        },
      },
    });
    Worker.prototype.postMessage = function (message, ...args) {
      if (message.kind === "hover") window.hoverQuery = message.options;
      if (message.kind === "points" && message.target.kind === "screen")
        window.screens.push({ ...message.target, paths: message.paths });
      return post.call(this, message, ...args);
    };
    const NativePath = globalThis.Path2D;
    window.outlines = 0;
    window.paints = 0;
    window.Path2D = class extends NativePath {
      constructor(...args) {
        super(...args);
        window.outlines += 1;
      }
    };
    const fill = CanvasRenderingContext2D.prototype.fill;
    CanvasRenderingContext2D.prototype.fill = function (...args) {
      if (args[0] instanceof NativePath) window.paints += 1;
      return fill.apply(this, args);
    };
  });
  await page.goto(url);
  await page.getByText("Choose file").waitFor();
  async function drop(name, bytes) {
    await page.locator(".workspace").evaluate(
      (area, { name, bytes }) => {
        const transfer = new DataTransfer();
        transfer.items.add(
          new File([new Uint8Array(bytes)], name, { type: "text/csv" }),
        );
        area.dispatchEvent(
          new DragEvent("drop", {
            bubbles: true,
            cancelable: true,
            dataTransfer: transfer,
          }),
        );
      },
      { name, bytes: [...bytes] },
    );
  }
  const csv = await readFile("tests/import/utf8_bom.csv");
  await drop("invalid.csv", Buffer.from('time,signal\n0,1\n1,"broken'));
  await page.getByRole("status").locator(".error").waitFor();
  await drop("utf8_bom.csv", csv);
  const canvas = page.getByRole("img", { name: "signal vs time" });
  await canvas.waitFor();
  await page.waitForFunction(() => window.paints > 0);
  const first = await page.evaluate(() => ({
    width: document.querySelector("canvas").width,
    paintCount: window.paints,
    cached: window.outlines,
  }));
  assert.ok(
    first.cached > 0 && first.paintCount > first.cached,
    "labels must reuse glyph paths",
  );
  const ink = await canvas.evaluate((c) => {
    const pixels = c
      .getContext("2d")
      .getImageData(0, 0, c.width, c.height).data;
    let dark = 0;
    for (let i = 0; i < pixels.length; i += 4)
      if (pixels[i] < 100 && pixels[i + 3] > 0) ++dark;
    return dark;
  });
  assert.ok(ink > 300, "expected visible axes, labels and a trace");
  let readBlob = false;
  async function save(choice) {
    if (readBlob) {
      await page.getByRole("button", { name: "Save SVG" }).click();
      if (choice) {
        const dialog = page.getByRole("dialog", { name: "Save SVG" });
        await dialog.getByRole("button", { name: choice }).click();
        await dialog.waitFor({ state: "hidden" });
      }
      const file = await page.waitForFunction(() => window.savedSvg);
      const { name, text } = await file.jsonValue();
      await page.evaluate(() => {
        window.savedSvg = null;
      });
      assert.equal(name, "fig1.svg");
      return Buffer.from(text);
    }
    const next = page.waitForEvent("download");
    await page.getByRole("button", { name: "Save SVG" }).click();
    const file = await next;
    assert.equal(file.suggestedFilename(), "fig1.svg");
    return readFile(await file.path());
  }
  const svg = await save();
  if (process.env.FIGLAB_OUTPUT)
    await writeFile(process.env.FIGLAB_OUTPUT, svg);
  await page.setViewportSize({ width: 620, height: 690 });
  await page.waitForFunction(
    ({ width, paintCount }) =>
      document.querySelector("canvas").width !== width &&
      window.paints > paintCount,
    first,
  );
  const resized = await save();
  // Exercise two real downloads. Read subsequent SVGs at the link so a
  // browser's automatic download limit cannot discard a fast series of saves.
  await page.evaluate(() => {
    const click = HTMLAnchorElement.prototype.click;
    HTMLAnchorElement.prototype.click = function () {
      if (!this.download) return click.call(this);
      const name = this.download;
      void fetch(this.href)
        .then((r) => r.text())
        .then((text) => {
          window.savedSvg = { name, text };
        });
    };
  });
  readBlob = true;
  if (process.env.FIGLAB_RESIZED_OUTPUT)
    await writeFile(process.env.FIGLAB_RESIZED_OUTPUT, resized);
  assert.equal(await page.evaluate(() => window.outlines), first.cached);
  const xml = svg.toString();
  assert.match(xml, /<path class="trace"[^>]*L/);
  for (const label of ["signal", "time"])
    assert.ok(xml.includes(">" + label + "</text>"));
  assert.deepEqual(resized, svg, "resize must not change the export");
  if (process.env.FIGLAB_REFERENCE)
    assert.deepEqual(svg, await readFile(process.env.FIGLAB_REFERENCE));
  if (process.env.FIGLAB_SCREENSHOT)
    await page.screenshot({
      path: process.env.FIGLAB_SCREENSHOT,
      fullPage: true,
    });
  await drop("unsorted.csv", Buffer.from("x,y\n2,0\n1,3\n"));
  await page.getByRole("status").locator(".error").waitFor();
  assert.equal(
    await page.getByRole("heading", { level: 1 }).innerText(),
    "utf8_bom.csv",
  );
  assert.deepEqual(await save(), svg, "a failed drop must keep the last plot");
  await page.getByRole("button", { name: "Plot histogram" }).click();
  await page.getByRole("img", { name: "count vs x" }).waitFor();
  assert.equal((await save()).toString().match(/class="trace"/g).length, 2);
  // Several series are selected from one table, without reading the file again.
  await page.setViewportSize({ width: 1280, height: 810 });
  await drop(
    "scan.tsv",
    Buffer.from(
      "step\tenergy\tsignal\tstate\n0\t3\t6\ton\n1\t4\t1\toff\n2\t5\t4\ton\n3\t6\t2\ton\n",
    ),
  );
  const series = (name) =>
    page.getByRole("checkbox", { name: "Y series " + name, exact: true });
  const axis = (name) =>
    page.getByRole("radio", { name: "X axis " + name, exact: true });
  await page
    .getByText("UTF-8 · tab-separated · header", { exact: true })
    .waitFor();
  assert.ok(await axis("step").isChecked());
  assert.ok(await series("state").isDisabled());
  assert.ok(await series("energy").isChecked());
  assert.ok(await series("signal").isChecked());
  const multi = await save();
  assert.equal(multi.toString().match(/class="trace"/g)?.length, 2);
  assert.match(multi.toString(), /#1f77b4/);
  await page.waitForFunction(() => {
    const canvas = document.querySelector("canvas");
    const data = canvas
      .getContext("2d")
      .getImageData(0, 0, canvas.width, canvas.height).data;
    for (let i = 0; i < data.length; i += 4)
      if (
        data[i] === 31 &&
        data[i + 1] === 119 &&
        data[i + 2] === 180 &&
        data[i + 3] === 255
      )
        return true;
    return false;
  });
  if (process.env.FIGLAB_MULTI_SCREENSHOT)
    await page.screenshot({
      path: process.env.FIGLAB_MULTI_SCREENSHOT,
      fullPage: true,
    });
  // Temporary operations affect screen requests, never the graph or its export.
  const legend = page.getByRole("group", { name: "Legend" });
  const labels = legend.locator(".legend-label");
  assert.equal(await labels.count(), 2);
  assert.ok(
    await labels.evaluateAll((nodes) =>
      nodes.every((n) => n.scrollWidth <= n.clientWidth + 1),
    ),
    "short legend names must fit in WebKit too",
  );
  const entry = (name) => legend.getByRole("button", { name, exact: true });
  const box = await page
    .getByRole("img", { name: "value vs step" })
    .boundingBox();
  const cx = box.x + box.width * 0.55;
  const cy = box.y + box.height * 0.45;
  await page.mouse.move(cx, cy);
  await page.waitForFunction(() => window.hoverQuery);
  const q = await page.evaluate(() => window.hoverQuery);
  const [left, right, bottom, top] = q.bounds;
  const px = cx - q.x + ((1 - left) / (right - left)) * q.width;
  const py = cy - q.y + ((top - 1) / (top - bottom)) * q.height;
  await page.mouse.move(px, py);
  const live = page.locator(".plot-tip:not(.pinned)");
  const pinned = page.locator(".plot-tip.pinned");
  await live.getByText("signal", { exact: true }).waitFor();
  assert.equal(await live.locator(".plot-value").count(), 1);
  await page.keyboard.press("h");
  await live.getByText("energy", { exact: true }).waitFor();
  assert.equal(await live.locator(".plot-value").count(), 2);
  if (process.env.FIGLAB_HOVER_SCREENSHOT)
    await page.screenshot({
      path: process.env.FIGLAB_HOVER_SCREENSHOT,
      fullPage: true,
    });
  await page.mouse.click(px, py);
  await pinned.waitFor();
  await page.mouse.move(5, 5);
  await page.keyboard.press("Control+c");
  await page.waitForFunction(() => window.copied);
  assert.equal(
    await page.evaluate(() => window.copied),
    "energy\t1\t4\t1\nsignal\t1\t1\t1",
  );
  assert.ok(await pinned.isVisible());
  assert.deepEqual(
    await save(),
    multi,
    "a pinned reading must stay out of the SVG",
  );
  await page.keyboard.press("Escape");
  await pinned.waitFor({ state: "hidden" });
  await page
    .getByRole("button", { name: "Unified hover", exact: true })
    .click();
  await page.mouse.move(cx, cy);
  await page.mouse.wheel(0, -160);
  await page.waitForFunction(() => window.screens.at(-1)?.xRange?.[0] > 0);
  const zoom = await page.evaluate(() => window.screens.at(-1).xRange);
  assert.ok(zoom[1] < 3);
  async function drag(dx, dy) {
    await page.mouse.move(cx - 40, cy - 35);
    await page.mouse.down();
    await page.mouse.move(cx + dx, cy + dy, { steps: 4 });
    await page.mouse.up();
  }
  await drag(60, 45);
  await page.waitForFunction(([lo, hi]) => {
    const bounds = window.screens.at(-1)?.xRange;
    return bounds && bounds[1] - bounds[0] < (hi - lo) * 0.7;
  }, zoom);
  const start = await page.evaluate(() => window.screens.at(-1).xRange[0]);
  // A toolbar click leaves focus on its button. Space must pan the plot.
  await page.getByRole("button", { name: "Reset view" }).focus();
  await page.mouse.move(cx, cy);
  await page.keyboard.down("Space");
  await drag(10, 5);
  await page.keyboard.up("Space");
  await page.waitForFunction(
    (x) => window.screens.at(-1)?.xRange?.[0] < x,
    start,
  );
  await entry("signal").click();
  await page.waitForFunction(() => window.screens.at(-1).paths.length === 1);
  assert.equal(await entry("signal").getAttribute("aria-pressed"), "false");
  assert.ok(await series("signal").isChecked());
  await page.getByRole("button", { name: "Save SVG" }).click();
  await page
    .getByRole("dialog", { name: "Save SVG" })
    .getByRole("button", { name: "Cancel" })
    .click();
  assert.equal(await page.evaluate(() => window.savedSvg), null);
  assert.deepEqual(await save("Export as defined"), multi);
  await page.mouse.dblclick(cx, cy);
  await page.waitForFunction(() => !window.screens.at(-1).xRange);
  await entry("signal").dblclick();
  assert.equal(await entry("energy").getAttribute("aria-pressed"), "false");
  assert.equal(await entry("signal").getAttribute("aria-pressed"), "true");
  await entry("signal").dblclick();
  await page.waitForFunction(() => window.screens.at(-1).paths.length === 2);
  const logY = page.getByRole("button", { name: "Log Y", exact: true });
  await logY.click();
  await page.waitForFunction(() => window.screens.at(-1).logY);
  assert.deepEqual(await save("Export as defined"), multi);
  await entry("signal").click();
  await page.waitForFunction(() => window.screens.at(-1).paths.length === 1);
  await page.mouse.move(cx, cy);
  await page.mouse.wheel(0, -160);
  await page.waitForFunction(() => window.screens.at(-1).xRange);
  const savedRange = await page.evaluate(() => window.screens.at(-1).xRange);
  const shown = await save("Export as shown");
  assert.doesNotMatch(shown.toString(), /#1f77b4/);
  assert.match(shown.toString(), /class="trace"/);
  assert.deepEqual(await save(), shown);
  const apply = page.getByRole("button", { name: "Apply view to figure" });
  assert.ok(await apply.isDisabled());
  await page.getByRole("button", { name: "Auto range" }).click();
  await page.waitForFunction(() => !window.screens.at(-1).xRange);
  await page.getByRole("button", { name: "Reset view" }).click();
  await page.waitForFunction(() => window.screens.at(-1).xRange);
  assert.deepEqual(
    await page.evaluate(() => window.screens.at(-1).xRange),
    savedRange,
  );
  await entry("signal").click();
  await logY.click();
  await page.waitForFunction(() => !window.screens.at(-1).logY);
  assert.deepEqual(await save("Export as defined"), shown);
  await apply.click();
  assert.deepEqual(await save(), multi);
  await series("energy").click();
  await page.getByRole("img", { name: "signal vs step" }).waitFor();
  const one = await save();
  assert.equal(one.toString().match(/class="trace"/g)?.length, 1);
  await axis("energy").click();
  await page.getByRole("img", { name: "signal vs energy" }).waitFor();
  const changed = await save();
  assert.match(changed.toString(), />energy<\/text>/);
  await axis("signal").click();
  await page.getByRole("status").locator(".error").waitFor();
  assert.ok(await axis("energy").isChecked());
  assert.deepEqual(
    await save(),
    changed,
    "an invalid x must not replace the graph",
  );
  await page.setViewportSize({ width: 390, height: 770 });
  await series("step").click();
  await page.getByRole("img", { name: "value vs energy" }).waitFor();
  assert.equal(
    await page.evaluate(() => document.documentElement.scrollWidth),
    390,
  );
  assert.equal((await save()).toString().match(/class="trace"/g)?.length, 2);
  // The time axis and the table use the same calendar, independent of local time.
  await page.setViewportSize({ width: 1200, height: 820 });
  const tableFile = [
    "timestamp,voltage,state,mode,channel,sample",
    "s,mV,code,code,id,index",
    ...Array.from({ length: 120 }, (_, i) =>
      [
        new Date(Date.UTC(2026, 2, 1, 0, i))
          .toISOString()
          .slice(0, 19)
          .replace("T", i % 2 ? "T" : " "),
        i === 1 ? "" : i === 0 ? "1.2345678901234567" : String(i / 10),
        "on",
        "run",
        "A",
        String(i),
      ].join(","),
    ),
  ];
  await drop("table.csv", Buffer.from(tableFile.join("\n")));
  await page.getByRole("heading", { level: 1, name: "table.csv" }).waitFor();
  const timeMode = page.getByRole("combobox", { name: "X-axis labels" });
  assert.equal(await timeMode.inputValue(), "calendar");
  assert.ok(
    await page.getByRole("button", { name: "Log X", exact: true }).isDisabled(),
  );
  const beforeTable = await save();
  assert.match(beforeTable.toString(), /timestamp \(2026-03-01\)/);
  assert.match(beforeTable.toString(), /00:00:00/);
  await page.setViewportSize({ width: 980, height: 790 });
  assert.deepEqual(await save(), beforeTable);
  await page.setViewportSize({ width: 1200, height: 820 });
  if (process.env.FIGLAB_TIME_SCREENSHOT)
    await page.screenshot({
      path: process.env.FIGLAB_TIME_SCREENSHOT,
      fullPage: true,
    });
  await timeMode.selectOption("elapsed");
  await page
    .getByRole("img", { name: "value vs timestamp (elapsed s)" })
    .waitFor();
  await series("sample").click();
  await page
    .getByRole("img", { name: "voltage vs timestamp (elapsed s)" })
    .waitFor();
  assert.equal(await timeMode.inputValue(), "elapsed");
  assert.match((await save()).toString(), /timestamp \(elapsed s\)/);
  await axis("sample").click();
  await timeMode.waitFor({ state: "hidden" });
  assert.doesNotMatch((await save()).toString(), /2026-03-01|elapsed s/);
  await axis("timestamp").click();
  await timeMode.waitFor();
  assert.equal(await timeMode.inputValue(), "calendar");
  await series("sample").click();
  assert.deepEqual(await save(), beforeTable);
  await page.getByRole("button", { name: "Table", exact: true }).click();
  const table = page.getByRole("table", { name: "Imported data" });
  const scroll = page.getByRole("region", { name: "Scroll data" });
  await table.getByRole("columnheader", { name: "voltage (mV)" }).waitFor();
  await table.getByText("2026-03-01T00:00:00", { exact: true }).waitFor();
  assert.equal(await table.getByText("1.2345678901234567").count(), 1);
  await table.getByRole("img", { name: "Missing" }).waitFor();
  await drop("other.csv", Buffer.from("x,y\n0,0\n1,1"));
  await page.getByRole("dialog", { name: "table.csv" }).waitFor();
  assert.ok((await table.getByRole("row").count()) < 30);
  if (process.env.FIGLAB_TABLE_SCREENSHOT)
    await page.screenshot({
      path: process.env.FIGLAB_TABLE_SCREENSHOT,
      fullPage: true,
    });
  await page.getByRole("spinbutton", { name: "Index" }).fill("70");
  await page.getByRole("button", { name: "Go", exact: true }).click();
  await table.getByRole("rowheader", { name: "70", exact: true }).waitFor();
  await scroll.press("End");
  await table.getByRole("rowheader", { name: "119", exact: true }).waitFor();
  await scroll.evaluate((node) => {
    node.scrollLeft = node.scrollWidth;
  });
  await table.getByRole("columnheader", { name: "sample (index)" }).waitFor();
  await table.getByRole("cell", { name: "119", exact: true }).waitFor();
  await page.keyboard.press("Escape");
  await table.waitFor({ state: "hidden" });
  assert.deepEqual(await save(), beforeTable);
  await drop(
    "midnight.csv",
    Buffer.from("stamp,y\n1969-12-31 23:59:59,1\n1970-01-01T00:00:00,2\n"),
  );
  await page.getByRole("heading", { name: "midnight.csv" }).waitFor();
  const midnight = (await save()).toString();
  assert.match(midnight, /1969-12-31 23:59:59/);
  assert.match(midnight, /1970-01-01 00:00:00/);
  // Observe the real worker boundary. The prefix must be painted before
  // the full read starts. Keep the bytes inside the test page.
  await page.evaluate(() => {
    const post = Worker.prototype.postMessage;
    window.previews = [];
    Worker.prototype.postMessage = function (message, ...args) {
      if (message.kind === "open" && message.file.size > 1024 * 1024) {
        const c = document.querySelector(".importing canvas");
        const painted =
          c?.getContext("2d").getImageData(0, 0, 1, 1).data[3] === 255;
        window.previews.push(painted);
        if (message.file.name === "cancel.csv") {
          post.call(this, message, ...args);
          document.querySelector(".importing button").click();
          return;
        }
      }
      return post.call(this, message, ...args);
    };
  });
  async function large(name, last) {
    await page.locator(".workspace").evaluate(
      (area, { name, last }) => {
        const transfer = new DataTransfer();
        transfer.items.add(
          new File(["x,a\n", "0,1\n".repeat(262144), last], name),
        );
        area.dispatchEvent(
          new DragEvent("drop", {
            bubbles: true,
            cancelable: true,
            dataTransfer: transfer,
          }),
        );
      },
      { name, last },
    );
  }
  await large("large.csv", "1,8");
  await page.getByRole("heading", { name: "large.csv" }).waitFor();
  const largeSvg = await save();
  assert.match(largeSvg.toString(), />a<\/text>/);
  await large("late.csv", "1,bad");
  await page.getByRole("status").locator(".error").waitFor();
  assert.deepEqual(await save(), largeSvg);
  await large("cancel.csv", "1,99");
  await page.getByRole("heading", { name: "large.csv" }).waitFor();
  assert.equal(await page.getByRole("status").locator(".error").count(), 0);
  assert.deepEqual(await save(), largeSvg);
  assert.deepEqual(await page.evaluate(() => window.previews), [
    true,
    true,
    true,
  ]);
  // Correct a rejected file without choosing it again. The sample is isolated.
  await drop("fix.txt", Buffer.from("t,v\n0,12\n1,ERR\n2,14\n3,15\n4,18"));
  await page.getByRole("button", { name: "Edit settings for fix.txt" }).click();
  const settings = page.getByRole("dialog", { name: "Import settings" });
  const sample = settings.getByRole("table", { name: "Import preview" });
  await settings.getByLabel("Delimiter").selectOption("comma");
  await settings.getByRole("textbox", { name: "Missing values" }).fill("ERR");
  await settings
    .getByRole("textbox", { name: "Column names" })
    .fill("time voltage");
  await sample.getByRole("columnheader", { name: "voltage" }).waitFor();
  await sample.getByRole("cell", { name: "—" }).waitFor();
  if (process.env.FIGLAB_SETTINGS_SCREENSHOT)
    await page.screenshot({ path: process.env.FIGLAB_SETTINGS_SCREENSHOT });
  const submit = settings.getByRole("button", { name: "Reimport file" });
  await submit.click();
  await page.getByRole("heading", { name: "fix.txt" }).waitFor();
  const edited = await save();
  assert.match(edited.toString(), />voltage<\/text>/);
  const edit = page.getByRole("button", { name: "Edit import settings" });
  await edit.click();
  await sample.getByRole("columnheader", { name: "voltage" }).waitFor();
  assert.equal(await settings.getByLabel("Delimiter").inputValue(), "comma");
  await settings.getByLabel("Delimiter").selectOption("tab");
  await settings.locator(".error").waitFor();
  await submit.click();
  await page.getByRole("status").locator(".error").waitFor();
  assert.deepEqual(await save(), edited);
  await edit.click();
  await sample.getByRole("columnheader", { name: "voltage" }).waitFor();
  await settings.getByRole("button", { name: "Cancel" }).click();
  assert.deepEqual(await save(), edited);
  // Repeated source labels stay distinct across the panel, table and preview.
  await drop(
    "repeated.csv",
    Buffer.from("x,rate,/s,rate,/s\r\n0,1,2,3,4\r\n1,5,6,7,8\r\n"),
  );
  await page.getByRole("heading", { name: "repeated.csv" }).waitFor();
  assert.deepEqual(await labels.allTextContents(), [
    "rate",
    "col3",
    "col4",
    "col5",
  ]);
  await page
    .getByRole("region", { name: "Column selection" })
    .getByText("col4 · rate", { exact: true })
    .waitFor();
  assert.equal(
    await page
      .getByLabel("Fit series")
      .locator('option[value="col4"]')
      .textContent(),
    "col4 · rate",
  );
  await series("col4 · rate").click();
  assert.equal((await save()).toString().match(/class="trace"/g)?.length, 3);
  assert.ok(await series("rate").isChecked());
  assert.ok(!(await series("col4 · rate").isChecked()));
  await page.getByRole("button", { name: "Table", exact: true }).click();
  await table.getByRole("columnheader", { name: "col3 · /s" }).waitFor();
  await page.keyboard.press("Escape");
  await table.waitFor({ state: "hidden" });
  await edit.click();
  await sample.getByRole("columnheader", { name: "col5" }).waitFor();
  await settings
    .getByRole("textbox", { name: "Column names" })
    .fill("x a b a c");
  await settings.getByText(/E3008/).waitFor();
  await settings.getByRole("button", { name: "Cancel" }).click();
  // Keep every override on reopen. Check the two switches against the sample.
  await page.setViewportSize({ width: 390, height: 770 });
  await drop(
    "example.txt",
    Buffer.from(
      "// source\nnotes\ntime;signal\ns;V\n0,0;1,5\n1,0;4,3\n2,0;2,7",
    ),
  );
  await page.getByRole("heading", { name: "example.txt" }).waitFor();
  await edit.click();
  await sample.getByRole("cell", { name: "1.5" }).waitFor();
  const choices = {
    encoding: "utf8",
    sep: "semicolon",
    decimal: "comma",
    header: "2",
  };
  for (const [key, value] of Object.entries(choices))
    await settings.locator("select[name=" + key + "]").selectOption(value);
  await settings.getByLabel("Metadata lines to skip").fill("1");
  await settings.getByLabel("Comment prefix").fill("  //");
  await settings.getByRole("textbox", { name: "Missing values" }).fill("4,3");
  await settings
    .getByRole("textbox", { name: "Column names" })
    .fill("interval value2");
  await sample.getByRole("columnheader", { name: "value2 (V)" }).waitFor();
  await sample.getByRole("cell", { name: "—" }).waitFor();
  assert.ok(
    await settings.evaluate((node) => node.scrollWidth === node.clientWidth),
  );
  await submit.click();
  await page.getByRole("img", { name: "value2 vs interval" }).waitFor();
  await edit.click();
  for (const [key, value] of Object.entries(choices))
    assert.equal(
      await settings.locator("select[name=" + key + "]").inputValue(),
      value,
    );
  assert.equal(
    await settings.getByLabel("Metadata lines to skip").inputValue(),
    "1",
  );
  assert.equal(await settings.getByLabel("Comment prefix").inputValue(), "//");
  assert.equal(
    await settings
      .getByRole("textbox", { name: "Missing values" })
      .inputValue(),
    "4,3",
  );
  assert.equal(
    await settings.getByRole("textbox", { name: "Column names" }).inputValue(),
    "interval value2",
  );
  await settings.getByLabel("Empty fields only").check();
  await sample.getByRole("cell", { name: "4.3" }).waitFor();
  await settings.getByLabel("Empty fields only").uncheck();
  await sample.getByRole("cell", { name: "—" }).waitFor();
  await settings.getByLabel("No comments").check();
  await settings.locator(".error").waitFor();
  await settings.getByLabel("No comments").uncheck();
  await sample.getByRole("cell", { name: "1.5" }).waitFor();
  await page.keyboard.press("Escape");
  await settings.waitFor({ state: "hidden" });
  await checkBars(page, drop, save);
  await checkFit(page, drop, save);
  await checkHelp(page);
  await checkReference(page);
  assert.deepEqual(failures, []);
  console.log(
    browserType.name(),
    browser.version(),
    url,
    svg.length,
    "SVG bytes",
    first,
  );
} finally {
  await browser?.close();
  await server?.close();
}
