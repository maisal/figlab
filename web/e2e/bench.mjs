// Measure the production build on localhost. Timings are observations (spec.md 13).
import assert from "node:assert/strict";
import { appendFile, mkdir, writeFile } from "node:fs/promises";
import { cpus, release, totalmem } from "node:os";
import { chromium } from "playwright";
import { preview } from "vite";

const viewport = { width: 1440, height: 920 };
const repeats = 7;

// Each action starts after the last worker reply was drawn. Use the browser
// clock for both ends, excluding Playwright's own waiting and transport.
function instrument() {
  for (const type of [
    "change",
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
  window.largestReplyBytes = 0;
  new MutationObserver(() => {
    const s = window.sample;
    if (s?.worker === undefined || s.dom !== undefined) return;
    if (s.action === "gauss") {
      if (
        document.querySelector('.fit-panel table[aria-label="Fit parameters"]')
      )
        s.dom = performance.now() - s.start;
    } else {
      const points = document.querySelectorAll(
        ".plot-tip:not(.pinned) .plot-value small",
      );
      if (
        points.length &&
        points.length === s.hits.length &&
        Array.from(points).every((p) => p.textContent === "point " + s.index)
      ) {
        s.dom = performance.now() - s.start;
        s.exact = s.dom;
      }
    }
  }).observe(document, { subtree: true, childList: true, characterData: true });
  // Observe replies before the bridge attaches its handler. That handler
  // can finish painting before a later message listener gets to run.
  window.Worker = class extends Worker {
    constructor(...args) {
      super(...args);
      this.addEventListener("message", ({ data }) => {
        const s = window.sample;
        if (data.points instanceof ArrayBuffer) {
          window.largestReplyBytes = Math.max(
            window.largestReplyBytes,
            data.points.byteLength,
          );
          if (data.kind === "points") window.plotted = data.points;
        }
        if (data.kind === "points" && s?.id === data.id) s.replied = true;
        if (
          s?.query === data.id &&
          (data.kind === "hover" || data.kind === "fit")
        ) {
          const now = performance.now();
          s.worker = now - s.sent;
          if (data.kind === "hover") {
            s.first = now - s.start;
            s.hits = data.hits;
          } else {
            const { converged, npts, iterations, parameters, curve } = data.fit;
            s.fit = {
              converged,
              npts,
              iterations,
              parameters,
              coordinates: curve.length,
            };
          }
        }
      });
    }
    postMessage(message, ...args) {
      const s = window.sample;
      if (message.kind === "hover") window.hoverQuery = message.options;
      if (
        s?.start !== undefined &&
        ((s.action === "gauss" && message.kind === "fit") ||
          (s.index !== undefined && message.kind === "hover"))
      ) {
        s.query = message.id;
        s.sent = performance.now();
      }
      if (
        s?.start !== undefined &&
        (s.action !== "gauss" || s.fit) &&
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

function drop({ rows, peak }) {
  const chunks = [peak ? "step,signal\n" : "step,signal,energy\n"];
  const encoder = new TextEncoder();
  for (let start = 0; start < rows; start += 50_000) {
    let block = "";
    for (let i = start; i < Math.min(rows, start + 50_000); i++) {
      if (peak) {
        const t = (i - 50_000) / 13_000;
        const value = 200 + Math.round(5000 * Math.exp(-t * t)) + (i % 7) - 3;
        block += i + "," + value + "\n";
      } else {
        block +=
          [
            i,
            1 + (Math.floor(i / 1000) % 97),
            1 + (Math.floor(i / 2000) % 43),
          ].join(",") + "\n";
      }
    }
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

// Wait for the worker before allowing its wasm fetch to finish. Keep a
// reference to its memory on first access, then restore the native getter.
async function observeMemory(page) {
  const worker = page.waitForEvent("worker", {
    predicate: (w) => w.url().includes("compute.worker-"),
    timeout: 90_000,
  });
  await page.route("**/compute_bg-*.wasm", async (route) => {
    const compute = await worker;
    await compute.evaluate(() => {
      const proto = WebAssembly.Memory.prototype;
      const original = Object.getOwnPropertyDescriptor(proto, "buffer");
      Object.defineProperty(proto, "buffer", {
        configurable: true,
        get() {
          Object.defineProperty(proto, "buffer", original);
          self.computeMemory = this;
          return this.buffer;
        },
      });
    });
    await route.continue();
  });
  return async () =>
    (await worker).evaluate(() => self.computeMemory.buffer.byteLength);
}

async function benchmark(browser, url, rows, peak = false) {
  const page = await browser.newPage({ viewport, deviceScaleFactor: 1 });
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  const measureMemory = await observeMemory(page);
  await page.addInitScript(instrument);
  await page.goto(url);
  await page.getByText("Choose file").waitFor();

  const samples = {};
  async function time(action, type, perform, lines = 2, index) {
    await page.evaluate(
      (sample) => {
        window.sample = sample;
      },
      { type, action, index },
    );
    await perform();
    const sample = await page
      .waitForFunction(
        () => {
          const s = window.sample;
          return (
            s.exact !== undefined &&
            (s.action !== "gauss" || s.dom !== undefined) &&
            s
          );
        },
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
      worker,
      dom,
      fit,
      hits,
    } = await sample.jsonValue();
    await sample.dispose();
    await page.evaluate(() => {
      window.sample = null;
    });
    if (index !== undefined) {
      assert.deepEqual(
        hits.map((hit) => hit.series).sort(),
        action === "closest" ? [0] : [0, 1],
      );
      for (const hit of hits) {
        assert.equal(hit.index, index);
        assert.equal(hit.x, index);
        const expected =
          hit.series === 0
            ? 1 + (Math.floor(index / 1000) % 97)
            : 1 + (Math.floor(index / 2000) % 43);
        assert.equal(hit.y, expected);
      }
    } else assert.equal(count, lines, action);
    if (action === "gauss") {
      assert.equal(fit.npts, rows);
      assert.ok(fit.converged && fit.coordinates >= 4);
      assert.ok(
        Math.abs(fit.parameters.find((p) => p.name === "x0").value - 50000) < 1,
      );
    }
    if (action === "drop" && peak) assert.equal(preview, undefined);
    if (action === "drop" && !peak) {
      assert.ok(
        Number.isFinite(preview) && preview <= exact,
        "expected a preview before the full plot",
      );
    }
    assert.ok(
      Number.isFinite(first) && Number.isFinite(exact),
      "missing timing for " + action,
    );
    if (index !== undefined || fit) assert.ok(Number.isFinite(worker));
    (samples[action] ??= []).push({
      first: preview ?? (fit ? dom : first),
      exact,
      worker,
      index,
      iterations: fit?.iterations,
    });
    return range;
  }

  let bytes;
  await time(
    "drop",
    "drop",
    async () => {
      bytes = await page.evaluate(drop, { rows, peak });
    },
    peak ? 1 : 2,
  );
  if (rows === 10_000_000) assert.ok(bytes >= 100_000_000);
  const afterDrop = await measureMemory();
  if (peak) {
    const model = page.getByLabel("Fit model", { exact: true });
    for (let i = 0; i < repeats; i++) {
      await time("gauss", "change", () => model.selectOption("gauss"), 1);
      await time("off", "change", () => model.selectOption(""), 1);
    }
  } else {
    await interact(page, rows, time);
  }
  const memory = {
    afterDrop,
    afterCase: await measureMemory(),
    largestReply: await page.evaluate(() => window.largestReplyBytes),
  };
  assert.ok(
    afterDrop > 0 && memory.afterCase >= afterDrop && memory.largestReply > 0,
  );
  assert.deepEqual(errors, []);
  await page.close();
  return { data: peak ? "peak" : "steps", rows, bytes, samples, memory };
}

async function interact(page, rows, time) {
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
  for (const action of ["closest", "unified"]) {
    if (action === "unified")
      await page
        .getByRole("button", { name: "Unified hover", exact: true })
        .click();
    // Probe the center for the plot geometry. Pick original indices
    // inside steps and absent from the decimated screen data.
    await page.evaluate(() => {
      window.hoverQuery = null;
    });
    await page.mouse.move(x, y);
    await page.waitForFunction(() => window.hoverQuery);
    const points = await page.evaluate(
      ({ x, y, rows, repeats }) => {
        const q = window.hoverQuery;
        const [left, right, bottom, top] = q.bounds;
        const shown = new Set(
          new Float64Array(window.plotted).filter((_, i) => i % 2 === 0),
        );
        if (!shown.size) throw new Error("Expected the rendered points");
        return Array.from({ length: repeats }, (_, i) => {
          const step = Math.floor((rows * (i + 1)) / ((repeats + 1) * 1000));
          let index = 1000 * step + 500;
          while (shown.has(index)) index++;
          if (index >= rows)
            throw new Error("Expected an omitted original point");
          const value = 1 + (Math.floor(index / 1000) % 97);
          return {
            index,
            clientX: x - q.x + ((index - left) / (right - left)) * q.width,
            clientY: y - q.y + ((top - value) / (top - bottom)) * q.height,
          };
        });
      },
      { x, y, rows, repeats },
    );
    for (const { index, ...point } of points) {
      await time(
        action,
        "pointermove",
        () =>
          page.evaluate((point) => {
            document
              .querySelector(".plot-navigation")
              .dispatchEvent(
                new PointerEvent("pointermove", { ...point, bubbles: true }),
              );
          }, point),
        2,
        index,
      );
    }
  }
}

function summary(report) {
  const lines = [
    "## Quick Plot timings",
    "",
    "Headless browser (" +
      report.channel +
      ") " +
      report.browser +
      " on " +
      report.platform +
      " " +
      report.arch +
      ". Times in ms. No timing thresholds.",
    "",
    "Drop and navigation start at input. First marks the preview or initial draw. Exact marks the canvas update after the worker reply.",
    "Hide and show use the legend. Remove and add use the Y checkbox.",
    "",
    "Closest and unified run from pointer move to reply and tooltip. Gauss runs from model change to parameter table and curve.",
    "Worker is the search or fit round trip. It excludes panel dispatch and rendering.",
    "",
    "| Data | Rows | CSV (MB) | Action | Runs | Median worker | Median first | Median exact | Max exact |",
    "|---|---:|---:|---|---:|---:|---:|---:|---:|",
  ];
  for (const { data, rows, bytes, samples } of report.cases) {
    for (const [action, values] of Object.entries(samples)) {
      const sorted = (key) => values.map((s) => s[key]).sort((a, b) => a - b);
      const first = sorted("first"),
        exact = sorted("exact");
      const middle = Math.floor(values.length / 2);
      lines.push(
        "| " +
          [
            data,
            rows,
            (bytes / 1_000_000).toFixed(2),
            action,
            values.length,
            values[0].worker === undefined
              ? "—"
              : sorted("worker")[middle].toFixed(1),
            first[middle].toFixed(1),
            exact[middle].toFixed(1),
            exact.at(-1).toFixed(1),
          ].join(" | ") +
          " |",
      );
    }
  }
  lines.push(
    "",
    "### Compute memory",
    "",
    "Wasm capacity in decimal MB. The largest point buffer sent to the page is separate.",
    "",
    "| Data | Rows | After drop | After case | Largest reply (bytes) |",
    "|---|---:|---:|---:|---:|",
  );
  for (const { data, rows, memory } of report.cases) {
    lines.push(
      "| " +
        [
          data,
          rows,
          (memory.afterDrop / 1e6).toFixed(2),
          (memory.afterCase / 1e6).toFixed(2),
          memory.largestReply,
        ].join(" | ") +
        " |",
    );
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
    osRelease: release(),
    cpu: cpus()[0]?.model,
    logicalCpus: cpus().length,
    hostBytes: totalmem(),
    deviceScaleFactor: 1,
    arch: process.arch,
    viewport,
    units: "ms",
    cases: [],
  };
  for (const rows of [100_000, 10_000_000])
    report.cases.push(
      await benchmark(browser, server.resolvedUrls.local[0], rows),
    );
  report.cases.push(
    await benchmark(browser, server.resolvedUrls.local[0], 100_000, true),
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
