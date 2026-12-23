// Exercise a real copy and paste event without changing the system clipboard.
import assert from "node:assert/strict";

const example = "x,y,tag\n1,2,a\n2,3,b\n3,5,c\n";

export async function checkTable(page) {
  const button = (name) => page.getByRole("button", { name, exact: true });
  const viewport = page.getByRole("region", { name: "Scroll data" });
  const cell = (row, column) =>
    viewport.locator(
      '[aria-rowindex="' +
        String(row + 2) +
        '"] [role="cell"][aria-colindex="' +
        String(column + 2) +
        '"]',
    );
  const file = page.locator('input[type="file"]').first();
  await file.setInputFiles({
    name: "calendar.csv",
    mimeType: "text/csv",
    buffer: Buffer.from(
      "timestamp,y\n2026-01-01 00:00:00,1\n2026-01-02 00:00:00,2\n",
    ),
  });
  await page.getByRole("heading", { level: 1, name: "calendar.csv" }).waitFor();
  await button("Table").click();
  await cell(0, 0).dblclick();
  const clock = page.getByRole("textbox", { name: "Cell value" });
  await clock.fill("2025-12-31T00:00:00");
  await clock.press("Enter");
  await page.getByRole("alert").filter({ hasText: "E4005" }).waitFor();
  assert.equal(await cell(0, 0).textContent(), "2026-01-01T00:00:00");
  await button("Cancel").click();
  await page.keyboard.press("Escape");
  await viewport.waitFor({ state: "hidden" });
  await file.setInputFiles({
    name: "grid.csv",
    mimeType: "text/csv",
    buffer: Buffer.from(example),
  });
  await page.getByRole("heading", { level: 1, name: "grid.csv" }).waitFor();
  await button("Table").click();
  const paste = async (text) =>
    viewport.evaluate((node, text) => {
      const clipboardData = new DataTransfer();
      clipboardData.setData("text/plain", text);
      node.dispatchEvent(
        new ClipboardEvent("paste", {
          clipboardData,
          bubbles: true,
          cancelable: true,
        }),
      );
    }, text);
  const copy = async () =>
    viewport.evaluate((node) => {
      const clipboardData = new DataTransfer();
      node.dispatchEvent(
        new ClipboardEvent("copy", {
          clipboardData,
          bubbles: true,
          cancelable: true,
        }),
      );
      return clipboardData.getData("text/plain");
    });
  await cell(0, 1).dblclick();
  const editor = page.getByRole("textbox", { name: "Cell value" });
  await editor.fill("-0");
  await editor.press("Enter");
  await cell(0, 1).filter({ hasText: "-0" }).waitFor();
  await cell(0, 0).click();
  await paste("1.1\t8\n2.1\tbad");
  await page.getByRole("alert").filter({ hasText: "E5008" }).waitFor();
  assert.equal(await cell(0, 0).textContent(), "1");
  assert.equal(await cell(0, 1).textContent(), "-0");
  await cell(0, 1).click();
  await paste('7\t"A ""blue"""\r\n\t""\r\n');
  await cell(1, 1).getByRole("img", { name: "Missing" }).waitFor();
  await cell(0, 1).click();
  await cell(1, 2).click({ modifiers: ["Shift"] });
  await page.screenshot({ path: "target/screenshots/table.png" });
  const text = await copy();
  assert.equal(text, '7\t"A ""blue"""\n\t""\n');
  await cell(1, 1).click();
  await paste(text);
  await cell(2, 1).getByRole("img", { name: "Missing" }).waitFor();
  assert.equal(await cell(1, 1).textContent(), "7");
  assert.equal(await cell(1, 2).textContent(), 'A "blue"');
  await button("New column").click();
  await paste("40\n41\n42");
  await cell(2, 3).filter({ hasText: "42" }).waitFor();
  await page.keyboard.press("Escape");
  await viewport.waitFor({ state: "hidden" });
}

export async function checkMatrix(page) {
  await page.getByRole("button", { name: "Table", exact: true }).click();
  const viewport = page.getByRole("region", { name: "Scroll data" });
  await page.getByRole("checkbox", { name: "Coordinates" }).check();
  await viewport.evaluate((node) => {
    node.scrollLeft = node.scrollWidth;
  });
  await viewport.getByText("9007199254740993", { exact: true }).waitFor();
  await viewport.getByText("18446744073709551615", { exact: true }).waitFor();
  await viewport.evaluate((node) => {
    node.scrollLeft = node.scrollWidth / 2 - 200;
  });
  await viewport.getByText("-0.25", { exact: true }).waitFor();
  await viewport.evaluate((node) => {
    node.scrollLeft = node.scrollWidth;
  });
  await viewport.getByText("18446744073709551615", { exact: true }).waitFor();
  await page.getByRole("checkbox", { name: "Coordinates" }).uncheck();
  await viewport.getByText("9007199254740993", { exact: true }).waitFor();
  await page.keyboard.press("Escape");
  await viewport.waitFor({ state: "hidden" });
}

// Reopening restores snapshots. The second session gets only the original
// file and the saved commands, with no clipboard or saved arrays.
export async function replayTable(page, path, history) {
  const result = await page.evaluate(
    async ([path, history, csv]) => {
      const { createPlotBridge } = await import(
        new URL(path, document.baseURI)
      );
      const saved = await createPlotBridge();
      const clean = await createPlotBridge();
      const source = new Map([["raw", new File([csv], "grid.csv")]]);
      const keys = ["x", "y", "tag", "column1"].map((name) => ({
        path: "root." + name,
      }));
      try {
        await saved.project({
          action: "open",
          dir: await window.dir("edited"),
        });
        for (const line of history.trim().split("\n")) {
          if (line.trim() && !line.trim().startsWith("//"))
            await clean.runCommand(line, source);
        }
        return {
          saved: await saved.tableCells(keys, 0, 3),
          replayed: await clean.tableCells(keys, 0, 3),
          sameGraph: (await saved.svg()) === (await clean.svg()),
        };
      } finally {
        saved.dispose();
        clean.dispose();
      }
    },
    [path, history, example],
  );
  assert.deepEqual(result.saved, [
    [1, 2, 3],
    [7, 7, null],
    ['A "blue"', 'A "blue"', ""],
    [40, 41, 42],
  ]);
  assert.deepEqual(result.replayed, result.saved);
  assert.ok(result.sameGraph);
}

export async function checkEditedOrder(page) {
  const button = (name) => page.getByRole("button", { name, exact: true });
  await button("Table").click();
  const table = page.getByRole("region", { name: "Scroll data" });
  await table.getByRole("cell", { name: "B", exact: true }).dblclick();
  const editor = page.getByRole("textbox", { name: "Cell value" });
  await editor.fill("C");
  await editor.press("Enter");
  await table.getByRole("cell", { name: "C", exact: true }).waitFor();
  await page.keyboard.press("Escape");
  await table.waitFor({ state: "hidden" });
  await button("Edit order").click();
  const dialog = page.getByRole("dialog", { name: "Custom order" });
  assert.equal(await dialog.getByRole("textbox").inputValue(), "A\nC");
  await dialog.getByRole("button", { name: "Apply order" }).click();
  await page.waitForFunction(
    () => !document.querySelector(".column-panel select:disabled"),
  );
  assert.equal(await page.getByRole("alert").count(), 0);

  // A script can leave a bar chart without any labels. Repair it through
  // the grid. The dialog must stay open until the user dismisses it.
  await button("Commands").click();
  await page
    .locator(".command-actions button:enabled")
    .filter({ hasText: /^Run$/ })
    .waitFor();
  const doc = page.locator(".commands .cm-content");
  await doc.focus();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.insertText('category = textcells(["\\N","\\N","\\N"])');
  await doc.press("Enter");
  await button("Save SVG").waitFor({ state: "hidden" });
  await button("Table").click();
  await table.getByRole("cell").first().dblclick();
  await editor.fill("Co");
  await editor.press("Enter");
  await table.getByRole("cell", { name: "Co", exact: true }).waitFor();
  await page.keyboard.press("Escape");
  await table.waitFor({ state: "hidden" });
  await button("Save SVG").waitFor();
  await button("Commands").click();
}
