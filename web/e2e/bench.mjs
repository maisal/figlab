// Measure the production build on localhost. Timings are observations (spec.md 13).
import assert from "node:assert/strict";
import { appendFile, mkdir, writeFile } from "node:fs/promises";
import { chromium } from "playwright";
import { preview } from "vite";

const viewport = { width: 1440, height: 920 };
const repeats = 7;

// Each action starts after the last worker reply was drawn. Use the browser
// clock for both ends, excluding Playwright's own waiting and transport.
function instrument() {
  for (const type of [
    "drop",
    "wheel",
    "pointerup",
    "pointermove",
    "dblclick",
    "click",
  ]) {
    document.addEventListener(
      type,
      () => {
        const s = window.sample;
        if (s?.type === type) s.start ??= performance.now();
      },
      true,
    );
  }
  // Observe replies before the bridge attaches its handler. That handler
  // can finish painting before a later message listener gets to run.
  window.Worker = class extends Worker {
    constructor(...args) {
      super(...args);
      this.addEventListener("message", ({ data }) => {
        const s = window.sample;
        if (data.kind === "points" && s?.id === data.id) s.replied = true;
      });
    }
    postMessage(message, ...args) {
      const s = window.sample;
      if (
        s?.start !== undefined &&
        message.kind === "points" &&
        message.target.kind === "screen"
      ) {
        s.id = message.id;
        s.range = message.target.xRange;
        s.lines = message.paths.length;
      }
      return super.postMessage(message, ...args);
    }
  };
  const ctx = CanvasRenderingContext2D.prototype;
  const fill = ctx.fill;
  ctx.fill = function (...args) {
    const result = fill.apply(this, args);
    const s = window.sample;
    // Preview draws all strokes before the first glyph.
    if (
      s?.type === "drop" &&
      s.preview === undefined &&
      this.canvas.getAttribute("aria-label") === "Partial plot"
    )
      s.preview = performance.now() - s.start;
    return result;
  };
  const restore = ctx.restore;
  ctx.restore = function (...args) {
    const result = restore.apply(this, args);
    const s = window.sample;
    // Navigation restores the visible canvas after compositing the series.
    if (
      s?.start !== undefined &&
      this.canvas.classList.contains("plot-navigation")
    ) {
      const elapsed = performance.now() - s.start;
      s.first ??= elapsed;
      if (s.replied) s.exact ??= elapsed;
    }
    return result;
  };
}

function drop(rows) {
  const chunks = ["step,signal,energy\n"];
  const encoder = new TextEncoder();
  for (let start = 0; start < rows; start += 50_000) {
    let block = "";
    for (let i = start; i < Math.min(rows, start + 50_000); i++)
      block +=
        [
          i,
          1 + (Math.floor(i / 1000) % 97),
          1 + (Math.floor(i / 2000) % 43),
        ].join(",") + "\n";
    chunks.push(encoder.encode(block));
  }
  const file = new File(chunks, "synthetic.csv", { type: "text/csv" });
  const transfer = new DataTransfer();
  transfer.items.add(file);
  document.querySelector(".workspace").dispatchEvent(
    new DragEvent("drop", {
      bubbles: true,
      cancelable: true,
      dataTransfer: transfer,
    }),
  );
  return file.size;
}

async function benchmark(browser, url, rows) {
  const page = await browser.newPage({ viewport, deviceScaleFactor: 1 });
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.addInitScript(instrument);
  await page.goto(url);
  await page.getByText("Choose file").waitFor();

  const samples = {};
  async function time(action, type, perform, lines = 2) {
    await page.evaluate((type) => {
      window.sample = { type };
    }, type);
    await perform();
    const sample = await page
      .waitForFunction(
        () => window.sample.exact !== undefined && window.sample,
        undefined,
        { timeout: 90_000 },
      )
      .catch(async (error) => {
        const state = await page.evaluate(() => window.sample);
        throw new Error(
          "No completed draw for " +
            action +
            " with " +
            rows +
            " rows " +
            JSON.stringify({ state, errors }),
          { cause: error },
        );
      });
    const {
      range,
      lines: count,
      first,
      exact,
      preview,
    } = await sample.jsonValue();
    await sample.dispose();
    assert.equal(count, lines, action);
    if (action === "drop") {
      assert.ok(
        Number.isFinite(preview) && preview <= exact,
        "expected a preview before the full plot",
      );
    }
    (samples[action] ??= []).push({ first: preview ?? first, exact });
    return range;
  }

  let bytes;
  await time("drop", "drop", async () => {
    bytes = await page.evaluate(drop, rows);
  });
  if (rows === 10_000_000) assert.ok(bytes >= 100_000_000);
  const box = await page.locator(".plot-navigation").boundingBox();
  const x = Math.round(box.x + box.width * 0.55);
  const y = Math.round(box.y + box.height * 0.45);
  const legend = page
    .getByRole("group", { name: "Legend" })
    .getByRole("button", { name: "signal", exact: true });
  const column = page.getByRole("checkbox", {
    name: "Y series signal",
    exact: true,
  });
  for (let i = 0; i < repeats; i++) {
    await page.mouse.move(x, y);
    const zoom = await time("wheel", "wheel", () => page.mouse.wheel(0, -130));
    assert.ok(zoom[1] - zoom[0] < rows - 1);
    await page.mouse.move(x - 94, y - 65);
    await page.mouse.down();
    await page.mouse.move(x + 85, y + 70);
    const boxZoom = await time("box", "pointerup", () => page.mouse.up());
    assert.ok(boxZoom[1] - boxZoom[0] < zoom[1] - zoom[0]);
    await page.keyboard.down("Space");
    await page.mouse.down();
    const pan = await time("pan", "pointermove", () =>
      page.mouse.move(x + 115, y + 82),
    );
    await page.mouse.up();
    await page.keyboard.up("Space");
    assert.ok(pan[0] < boxZoom[0]);
    assert.equal(
      await time("reset", "dblclick", () => page.mouse.dblclick(x, y)),
      undefined,
    );
    await time("hide", "click", () => legend.click(), 1);
    assert.equal(await legend.getAttribute("aria-pressed"), "false");
    assert.ok(await column.isChecked());
    await time("show", "click", () => legend.click());
    assert.equal(await legend.getAttribute("aria-pressed"), "true");
    await time("remove", "click", () => column.click(), 1);
    assert.ok(!(await column.isChecked()));
    await time("add", "click", () => column.click());
    assert.ok(await column.isChecked());
  }
  assert.deepEqual(errors, []);
  await page.close();
  return { rows, bytes, samples };
}

function summary(report) {
  const lines = [
    "## Quick Plot timings",
    "",
    "Headless browser (" +
      report.channel +
      ") " +
      report.browser +
      ". Times in ms, from event dispatch to Canvas commands. No timing thresholds.",
    "",
    "For a drop, first marks the preview and exact marks the full plot. For interactions, first marks the first Canvas update.",
    "Hide and show use the legend. Remove and add use the Y checkbox.",
    "",
    "| Rows | CSV (MB) | Action | Runs | Median first | Median exact | Max exact |",
    "|---:|---:|---|---:|---:|---:|---:|",
  ];
  for (const { rows, bytes, samples } of report.cases) {
    for (const [action, values] of Object.entries(samples)) {
      const sorted = (key) => values.map((s) => s[key]).sort((a, b) => a - b);
      const first = sorted("first"),
        exact = sorted("exact");
      const middle = Math.floor(values.length / 2);
      lines.push(
        "| " +
          [
            rows,
            (bytes / 1_000_000).toFixed(2),
            action,
            values.length,
            first[middle].toFixed(1),
            exact[middle].toFixed(1),
            exact.at(-1).toFixed(1),
          ].join(" | ") +
          " |",
      );
    }
  }
  return lines.join("\n") + "\n";
}

const server = await preview({
  root: "web",
  preview: { host: "127.0.0.1", port: 0 },
});
let browser;
try {
  browser = await chromium.launch({
    channel: process.env.BROWSER_CHANNEL || undefined,
  });
  const report = {
    commit: process.env.GITHUB_SHA,
    channel: process.env.BROWSER_CHANNEL || "chromium",
    browser: browser.version(),
    platform: process.platform,
    arch: process.arch,
    viewport,
    units: "ms",
    cases: [],
  };
  for (const rows of [100_000, 10_000_000])
    report.cases.push(
      await benchmark(browser, server.resolvedUrls.local[0], rows),
    );
  await mkdir("target", { recursive: true });
  await writeFile("target/bench.json", JSON.stringify(report, null, 2) + "\n");
  const text = summary(report);
  console.log(text);
  if (process.env.GITHUB_STEP_SUMMARY)
    await appendFile(process.env.GITHUB_STEP_SUMMARY, text);
} finally {
  await browser?.close();
  await server.close();
}
