import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

export async function checkHelp(page) {
  const url = page.url();
  const title = await page.title();
  const button = page.getByRole("button", { name: "Help", exact: true });
  const panel = page.getByRole("dialog", { name: "Help" });
  const field = panel.getByRole("searchbox");
  await button.press("Enter");
  await field.waitFor();
  assert.ok(await field.evaluate((el) => el === document.activeElement));
  await field.fill("no-such-topic");
  await panel.getByText("No topics found.").waitFor();
  await field.press("Escape");
  assert.equal(await field.inputValue(), "");
  await field.fill("GAUSS");
  await field.press("Enter");
  await panel.getByText("w > 0", { exact: true }).waitFor();
  const article = panel.getByRole("article");
  assert.ok(await article.evaluate((el) => el === document.activeElement));
  await article.evaluate((el) => {
    el.scrollTop = el.scrollHeight;
  });
  assert.ok(await article.evaluate((el) => el.scrollTop > 0));
  await panel.getByRole("link", { name: "fit", exact: true }).click();
  await panel.getByRole("heading", { name: "fit", exact: true }).waitFor();
  assert.equal(await article.evaluate((el) => el.scrollTop), 0);
  assert.equal(page.url(), url);
  assert.equal(await page.title(), title);
  await page.keyboard.press("Escape");
  await panel.waitFor({ state: "hidden" });
  assert.ok(await button.evaluate((el) => el === document.activeElement));

  const viewport = page.viewportSize();
  await page.setViewportSize({ width: 375, height: 740 });
  await button.click();
  await field.fill("plot");
  await panel.getByRole("link", { name: "plot", exact: true }).click();
  await panel.getByText("#rrggbbaa", { exact: true }).waitFor();
  for (const box of [panel, article, panel.getByRole("navigation")]) {
    assert.ok(await box.evaluate((el) => el.scrollWidth <= el.clientWidth));
  }
  await panel.getByRole("button", { name: "Close" }).click();
  await panel.waitFor({ state: "hidden" });
  await page.setViewportSize(viewport);
  assert.equal(page.url(), url);
}

export async function checkReference(page) {
  const link = page.getByRole("link", { name: "Reference" });
  assert.equal(await link.getAttribute("target"), "_blank");
  const url = new URL(await link.getAttribute("href"), page.url());
  const catalog = JSON.parse(await readFile("spec/commands.json", "utf8"));
  const paths = catalog.entries.map((e) => "#" + e.name);
  await page.goto(url.href);
  await page.getByRole("heading", { name: "load", exact: true }).waitFor();
  const nav = page.getByRole("navigation", { name: "Topics" });
  const links = await nav
    .getByRole("link")
    .evaluateAll((nodes) => nodes.map((a) => a.hash));
  assert.deepEqual(links.sort(), paths.sort());
  const field = page.getByRole("searchbox");
  await field.fill("no-such-topic");
  await page.getByText("No topics found.").waitFor();
  await field.press("Escape");
  assert.equal(await field.inputValue(), "");
  await field.fill("GAUSS");
  await field.press("Enter");
  await page.getByRole("heading", { name: "gauss", exact: true }).waitFor();
  assert.equal(new URL(page.url()).hash, "#gauss");
  await page.getByText("w > 0", { exact: true }).waitFor();
  await page.getByRole("link", { name: "Quick Plot" }).waitFor();
  assert.equal(await page.evaluate(() => window.scrollY), 0);
  await page.goto(url.href + "#fit");
  await page.getByRole("heading", { name: "fit", exact: true }).waitFor();
  for (const action of ["click", "enter"]) {
    await page.evaluate(() => window.scrollTo(0, 600));
    await field.fill("fit");
    assert.ok(await page.evaluate(() => window.scrollY > 0));
    if (action === "click") {
      await nav.getByRole("link", { name: "fit", exact: true }).click();
    } else {
      await field.press("Enter");
    }
    assert.equal(await field.inputValue(), "");
    assert.equal(await page.evaluate(() => window.scrollY), 0);
    assert.equal(
      await page.evaluate(() => document.activeElement?.tagName),
      "MAIN",
    );
  }
  await page.setViewportSize({ width: 375, height: 740 });
  await page.reload();
  await page.getByRole("heading", { name: "fit", exact: true }).waitFor();
  await page.getByText("chisq_red", { exact: true }).waitFor();
  assert.equal(
    await page.evaluate(() => document.documentElement.scrollWidth),
    375,
  );
  assert.equal(
    await page.getByRole("link", { name: "Quick Plot" }).getAttribute("href"),
    "./",
  );
}
