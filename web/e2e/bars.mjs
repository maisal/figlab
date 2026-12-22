import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

// For every exported bar, sample the same screen position on the canvas.
// Match page coordinates, including the margins and aspect ratio.
async function compare(page, svg, count) {
  assert.equal(svg.match(/class="trace"/g)?.length, count);
  const positions = await page.waitForFunction((xml) => {
    const canvas = document.querySelector("canvas");
    const ctx = canvas.getContext("2d");
    const root = new DOMParser().parseFromString(
      xml,
      "image/svg+xml",
    ).documentElement;
    const [, , width, height] = root
      .getAttribute("viewBox")
      .split(" ")
      .map(Number);
    const scale = Math.min(canvas.width / width, canvas.height / height);
    const box = canvas.getBoundingClientRect();
    const points = [];
    for (const path of root.querySelectorAll(".trace")) {
      const [x, y0, x1, y1] = path
        .getAttribute("d")
        .replace(/[ML]/g, "")
        .split(" ")
        .map(Number);
      if (x !== x1) throw new Error("expected vertical bars");
      const px = (canvas.width - width * scale) / 2 + x * scale;
      const py = (canvas.height - height * scale) / 2 + ((y0 + y1) * scale) / 2;
      const [r, g, b, a] = ctx.getImageData(px, py, 1, 1).data;
      const color = path.getAttribute("stroke") ?? "#000000";
      if (a !== 255 || r * 65536 + g * 256 + b !== parseInt(color.slice(1), 16))
        return null;
      points.push([
        box.left + (px * box.width) / canvas.width,
        box.top + (py * box.height) / canvas.height,
      ]);
    }
    return points;
  }, svg);
  return positions.jsonValue();
}

export async function checkBars(page, drop, save) {
  await page.setViewportSize({ width: 1200, height: 820 });
  await drop(
    "hardness.csv",
    await readFile("tests/figures/fig05-grouped-bars/data/hardness.csv"),
  );
  const mode = page.getByRole("combobox", { name: "Chart type" });
  const order = page.getByRole("combobox", { name: "Category order" });
  await order.waitFor();
  assert.equal(await mode.inputValue(), "group");
  const graph = (await save()).toString();
  assert.match(graph, />Fe<[^]*>Co<[^]*>Ni<[^]*>Cu<[^]*>Zn</);
  const pairs = await compare(page, graph, 10);
  if (process.env.FIGLAB_BARS_SCREENSHOT)
    await page.screenshot({
      path: process.env.FIGLAB_BARS_SCREENSHOT,
      fullPage: true,
    });
  await page.mouse.move(...pairs[1]);
  const tooltip = page.getByRole("tooltip");
  await tooltip.waitFor();
  assert.match(await tooltip.innerText(), /annealed[^]*Fe[^]*1\.2/);
  assert.ok(
    await page.getByRole("button", { name: "Log X", exact: true }).isDisabled(),
  );
  await page.keyboard.press("f");
  await page.getByText(/E5010: fitting/).waitFor();
  await page.mouse.wheel(0, -160);
  await page.getByText(/E5010: a coordinate range/).waitFor();
  await mode.selectOption("stack");
  await order.selectOption("name");
  const stacked = (await save()).toString();
  assert.match(stacked, />Co<[^]*>Cu<[^]*>Fe</);
  const stacks = await compare(page, stacked, 10);
  assert.equal(stacks[0][0], stacks[1][0]);
  assert.notEqual(pairs[0][0], pairs[1][0]);
  const annealed = page.getByRole("button", { name: "annealed", exact: true });
  await annealed.click();
  await page.getByRole("button", { name: "Log Y", exact: true }).click();
  assert.equal((await save("Export as defined")).toString(), stacked);
  const saved = (await save("Export as shown")).toString();
  assert.doesNotMatch(saved, /#1f77b4/);
  await compare(page, saved, 5);
  assert.equal((await save()).toString(), saved);
  await annealed.click();
  await page.getByRole("button", { name: "Log Y", exact: true }).click();
  await page.getByRole("button", { name: "Apply view to figure" }).click();
  assert.equal((await save()).toString(), stacked);
  await order.selectOption("custom");
  const dialog = page.getByRole("dialog", { name: "Custom order" });
  await dialog.getByRole("textbox").fill("Zn\nCu\nNi\nCo\nFe");
  await dialog.getByRole("button", { name: "Apply order" }).click();
  assert.match((await save()).toString(), />Zn<[^]*>Cu<[^]*>Ni</);
  await mode.selectOption("count");
  await compare(page, (await save()).toString(), 5);
  await page.getByRole("radio", { name: "X axis annealed" }).click();
  const bins = page.getByLabel("Bins");
  await bins.fill("3");
  await page.getByRole("button", { name: "Update", exact: true }).click();
  const histogram = (await save()).toString();
  assert.doesNotMatch(histogram, />Zn</);
  const centers = await compare(page, histogram, 3);
  await page.mouse.move(...centers[1]);
  await page.mouse.wheel(0, -90);
  await page.waitForFunction(() => window.screens.at(-1)?.xRange);
  assert.equal((await save("Export as defined")).toString(), histogram);
  const zoomed = (await save("Export as shown")).toString();
  assert.notEqual(zoomed, histogram);
  await compare(page, zoomed, 3);
  assert.equal((await save()).toString(), zoomed);
}
