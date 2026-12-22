// Run against the production build or a deployed copy. All data stays local.
import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import { chromium, firefox, webkit } from "playwright";
import { preview } from "vite";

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
  await page.getByText("Choose CSV").waitFor();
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
  await drop("invalid.csv", Buffer.from("time,signal\n0,broken"));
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
  async function save() {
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
  assert.equal(await page.getByRole("heading").innerText(), "utf8_bom.csv");
  assert.deepEqual(await save(), svg, "a failed drop must keep the last plot");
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
