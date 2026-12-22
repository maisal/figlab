import assert from "node:assert/strict";

export async function checkFit(page, drop, save) {
  await page.setViewportSize({ width: 1440, height: 1000 });
  const rows = Array.from({ length: 401 }, (_, i) => {
    const x = i / 100;
    const y =
      100 + 530 * Math.exp(-(((x - 2) / 0.33) ** 2)) + 2 * Math.sin(x * 50);
    return [x, y, 0.5 + 0.01 * x].join(",");
  });
  await drop(
    "peak.csv",
    Buffer.from(
      ["energy,signal,uncertainty", "meV,counts,counts", ...rows].join("\n"),
    ),
  );
  await page.getByRole("heading", { name: "peak.csv" }).waitFor();
  await page.evaluate(() => window.scrollTo(0, 0));
  const panel = page.locator(".fit-panel");
  const model = panel.getByLabel("Fit model");
  const series = panel.getByLabel("Fit series");
  const weights = panel.getByLabel("Fit weights");
  const success = panel.locator(".fit-ok");
  assert.equal(await series.inputValue(), "signal");
  const base = await save();
  await model.selectOption("gauss");
  await success.waitFor();
  await panel.getByText("401 points", { exact: true }).waitFor();
  await panel.getByRole("rowheader", { name: "fwhm" }).waitFor();
  const fit = await save();
  assert.match(fit.toString(), /stroke="#be3050"/);
  assert.doesNotMatch(fit.toString(), /Fit range/);
  await panel.getByRole("button", { name: "Copy", exact: true }).click();
  await page.waitForFunction(() => window.copied?.startsWith("name\tvalue"));
  const tsv = await page.evaluate(() => window.copied);
  const center = tsv
    .split("\n")
    .find((row) => row.startsWith("x0\t"))
    .split("\t");
  assert.ok(Math.abs(Number(center[1]) - 2) < 0.01);
  assert.ok(Number(center[2]) > 0);
  assert.equal(center[3], "meV");
  assert.match(tsv, /counts·meV/);

  const canvas = page.getByRole("img", { name: "value vs energy" });
  await canvas.scrollIntoViewIfNeeded();
  const box = await canvas.boundingBox();
  const x = box.x + box.width * 0.55;
  const y = box.y + box.height * 0.48;
  await page.mouse.move(x - 100, y);
  await page.keyboard.down("f");
  await page.mouse.down();
  await page.mouse.move(x + 110, y + 15, { steps: 5 });
  await page.mouse.up();
  await page.keyboard.up("f");
  await panel.getByText(/Selected X/).waitFor();
  await success.waitFor();
  const count = async () =>
    Number(
      (await panel.getByText(/^[0-9]+ points$/).innerText()).split(" ")[0],
    );
  const n = await count();
  assert.ok(n > 4 && n < 401);
  const end = page.getByRole("button", { name: "Fit range end" });
  const rect = await end.boundingBox();
  const selected = panel.getByText(/Selected X/);
  const before = await selected.innerText();
  await page.mouse.click(rect.x + 2, rect.y + 12);
  assert.equal(await selected.innerText(), before);
  await page.mouse.down();
  await page.mouse.move(rect.x + 36, rect.y + 12, { steps: 3 });
  await page.mouse.up();
  await success.waitFor();
  assert.ok((await count()) > n);
  const moved = await end.boundingBox();
  assert.ok(Math.abs(moved.x - rect.x - 34) < 1, "keep the grab offset");
  if (process.env.FIGLAB_FIT_SCREENSHOT)
    await page.screenshot({
      path: process.env.FIGLAB_FIT_SCREENSHOT,
      fullPage: true,
    });
  await panel.getByRole("button", { name: "Use visible range" }).click();
  await panel.getByText("401 points", { exact: true }).waitFor();
  await weights.selectOption("uncertainty");
  await success.waitFor();
  await panel.getByRole("button", { name: "Edit initial values" }).click();
  const width = panel.getByLabel("Initial w");
  await width.fill("-1");
  await panel.getByRole("button", { name: "Retry" }).click();
  await panel.getByRole("alert").filter({ hasText: "E5013" }).waitFor();
  await width.fill("0.4");
  await panel.getByRole("button", { name: "Preview", exact: true }).click();
  await panel.getByText("Showing the initial curve.").waitFor();
  assert.deepEqual(await save(), base);
  await panel.getByRole("button", { name: "Retry", exact: true }).click();
  await success.waitFor();
  await model.selectOption("line");
  await series.selectOption("uncertainty");
  await success.waitFor();
  assert.equal(await panel.getByRole("rowheader").count(), 2);
  await model.selectOption("");
  assert.deepEqual(await save(), base);

  // The model has a value here, but the input has no row at x = 3.5.
  await drop(
    "linear.csv",
    Buffer.from("x,signal\n1,1\n2,3\n3,5\n4,7\n5,9\n6,11"),
  );
  await page.getByRole("heading", { name: "linear.csv" }).waitFor();
  const fittedLine = page.locator(".plot-navigation");
  await page.evaluate(() => window.scrollTo(0, 0));
  await fittedLine.focus();
  const frame = await fittedLine.boundingBox();
  const cx = Math.round(frame.x + 0.55 * frame.width);
  const cy = Math.round(frame.y + 0.45 * frame.height);
  await page.evaluate(() => {
    window.hoverQuery = null;
    window.copied = null;
  });
  // The heading can appear before the first frame installs its hover listener.
  await page.waitForFunction(
    ({ cx, cy }) => {
      if (window.hoverQuery) return true;
      document.querySelector(".plot-navigation").dispatchEvent(
        new PointerEvent("pointermove", {
          clientX: cx,
          clientY: cy,
          pointerType: "mouse",
        }),
      );
      return false;
    },
    { cx, cy },
  );
  const q = await page.evaluate(() => window.hoverQuery);
  const [left, right, bottom, top] = q.bounds;
  // Release on an actual sample. Without the click guard this would pin it.
  const px = cx - q.x + ((3 - left) / (right - left)) * q.width;
  const py = cy - q.y + ((top - 5) / (top - bottom)) * q.height;
  await page.mouse.move(px - 80, py);
  await page.keyboard.down("f");
  await page.mouse.down();
  await page.mouse.move(px, py, { steps: 3 });
  await page.keyboard.up("f");
  await page.mouse.up();
  await selected.waitFor();
  await page.mouse.move(0, 0);
  assert.equal(await page.locator(".plot-tip.pinned").count(), 0);
  await page.mouse.click(px, py);
  await page.locator(".plot-tip.pinned").waitFor();
  await page.keyboard.press("Escape");
  await panel.getByRole("button", { name: "Use visible range" }).click();
  await model.selectOption("line");
  await success.waitFor();
  // The table can appear before the worker has drawn the new curve.
  await page.waitForFunction(() => {
    const canvas = document.querySelector(".plot-navigation");
    const pixels = canvas
      .getContext("2d")
      .getImageData(0, 0, canvas.width, canvas.height).data;
    for (let i = 0; i < pixels.length; i += 4) {
      if (pixels[i] === 190 && pixels[i + 1] === 48 && pixels[i + 2] === 80)
        return true;
    }
    return false;
  });
  await fittedLine.focus();
  await page.mouse.move(
    cx - q.x + ((3.5 - left) / (right - left)) * q.width,
    cy - q.y + ((top - 6) / (top - bottom)) * q.height,
  );
  const tooltip = page.getByRole("tooltip");
  await tooltip.getByText("line", { exact: true }).waitFor();
  assert.equal(await tooltip.locator("small").count(), 0);
  await page.keyboard.press("Control+c");
  await page.waitForFunction(() => window.copied);
  assert.match(await page.evaluate(() => window.copied), /^line\t3\.5\t6/);
}
