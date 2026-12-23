// Exercise real CodeMirror input, the separate language worker and the
// session worker. All source text and array values here are synthetic.
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { preview } from "vite";

const server = process.env.FIGLAB_URL
  ? undefined
  : await preview({ root: "web", preview: { host: "127.0.0.1", port: 0 } });
let browser;
let current;
try {
  browser = await chromium.launch({
    channel: process.env.BROWSER_CHANNEL || "chrome",
  });
  const page = await browser.newPage();
  current = page;
  page.setDefaultTimeout(12000);
  await page.addInitScript(() => {
    window.showDirectoryPicker = async () =>
      (await navigator.storage.getDirectory()).getDirectoryHandle("editor", {
        create: true,
      });
  });
  const errors = [];
  page.on("pageerror", (error) => {
    console.error(error);
    errors.push(error);
  });
  await page.goto(process.env.FIGLAB_URL ?? server.resolvedUrls.local[0]);
  const button = (name) => page.getByRole("button", { name, exact: true });
  const tab = (name) => page.getByRole("tab", { name, exact: true });
  const doc = page.locator(".commands .cm-content");
  const ready = () =>
    page
      .locator(".command-actions button:enabled")
      .filter({ hasText: /^Run$|^Run script$|^Save functions$/ })
      .waitFor();
  const type = async (source) => {
    await ready();
    await doc.focus();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.insertText(source);
  };
  const expectOutput = async (text) => {
    await page
      .locator(".command-work [aria-live]")
      .filter({ hasText: text })
      .waitFor();
    await ready();
  };
  await button("Commands").click();
  await type("array x = [0,1,2]");
  await page.locator(".token-keyword").filter({ hasText: "array" }).waitFor();
  await doc.press("Enter");
  await expectOutput("Ran one command");
  await type("sum(");
  await doc.press("Enter");
  await page.waitForFunction(
    () => document.querySelectorAll(".command-prompt .cm-line").length === 2,
  );
  assert.equal(await page.locator(".cm-line").last().textContent(), "    ");
  await page.keyboard.insertText("x)");
  await doc.press("Enter");
  await expectOutput("3");
  await doc.press("ArrowUp");
  assert.match(await doc.innerText(), /sum/);
  await doc.press("ArrowDown");
  await doc.locator(".cm-placeholder").waitFor();
  await type("let value = ");
  await doc.press("Shift+Enter");
  assert.equal(await page.locator(".cm-line").count(), 2);
  await page.keyboard.insertText("x[1]");
  await doc.press("Enter");
  await expectOutput("Ran one command");
  await type("let h = root.");
  await doc.press("Control+Space");
  await page
    .locator(".cm-completionLabel")
    .filter({ hasText: "value" })
    .waitFor();
  await doc.press("Escape");
  await type("help gauss");
  await page.locator(".token-name").filter({ hasText: "gauss" }).hover();
  await page
    .locator(".command-help")
    .filter({ hasText: "w > 0" })
    .first()
    .waitFor();
  await page.mouse.move(0, 0);
  await type("missing + 1");
  await page.locator(".command-errors").filter({ hasText: "E3001" }).waitFor();
  await button("New script").click();
  await type("let n = 9\nmissing\nlet n = 0");
  await button("Run script").click();
  await expectOutput("script.figc:2:1: E3001");
  await doc.press("ControlOrMeta+End");
  await doc.press("Shift+Home");
  await button("Run selection").click();
  await expectOutput("Ran one command");
  await button("New functions").click();
  await type("/// Twice its input\nfn twice(a) = a * 2");
  await button("Save functions").click();
  await expectOutput("Functions active");
  await type("fn twice(a) = twice(a)");
  await button("Save functions").click();
  await expectOutput("E3011");
  await tab("Command line").click();
  assert.equal((await doc.innerText()).trim(), "missing + 1");
  await type("twice(n + 3)");
  await doc.press("Enter");
  await expectOutput("6");
  await page.getByLabel("Search history").fill("twice");
  await button("Rerun").click();
  await page.locator(".recall").nth(1).waitFor();
  await page.getByLabel("Search history").clear();
  await button("Commands").click();
  await button("Commands").click();
  await tab("script.figc •").click();
  assert.match(await doc.innerText(), /missing/);
  await type(
    "array y = [1,2,3]\ny[1] = 4\ngraph g width=60mm height=45mm replace=true\nplot g y vs x replace=true",
  );
  await button("Run script").click();
  await expectOutput("Ran 4 commands");
  await button("Save SVG").waitFor();
  await page.locator(".command-errors").waitFor({ state: "hidden" });
  await page.screenshot({
    path: "target/screenshots/editor.png",
    fullPage: true,
  });
  await tab("Command line").click();
  await type("graph g width=60mm height=45mm");
  await doc.press("Enter");
  await expectOutput("1:7: E3008");
  await type("y[1]");
  await doc.press("Enter");
  await expectOutput("4");
  await type("for i in 0..2 do");
  await doc.press("Enter");
  await page.waitForFunction(
    () => document.querySelectorAll(".command-prompt .cm-line").length === 2,
  );
  assert.equal(await page.locator(".cm-line").last().textContent(), "    ");
  // A registry entry and a directory grant have separate lifetimes.
  const grant = (folder, value) =>
    page.evaluate(
      async ({ folder, value }) => {
        const dir = await (
          await navigator.storage.getDirectory()
        ).getDirectoryHandle(folder, { create: true });
        if (value !== undefined) {
          const handle = await dir.getFileHandle("pulse.csv", { create: true });
          const file = await handle.createWritable();
          await file.write("x,y\n" + value + ",1\n2,3\n");
          await file.close();
        }
        window.testFolder = dir;
        window.showDirectoryPicker = async () => window.testFolder;
      },
      { folder, value },
    );
  for (const [text, code] of [
    ["source abc def", "E4003"],
    ["source abc.foo", "E4004"],
    ["source abc typo=true", "E4001"],
  ]) {
    await type(text);
    await doc.press("Enter");
    await expectOutput(code);
  }
  await type("source // data folder\n    scans");
  await page.evaluate(() => {
    window.showDirectoryPicker = undefined;
  });
  await doc.press("Enter");
  await expectOutput("2:5: E5007: cannot read or write 'scans'");
  await page.evaluate(() => {
    window.showDirectoryPicker = async () => {
      throw new DOMException("Folder cancelled", "AbortError");
    };
  });
  await doc.press("Enter");
  await expectOutput(
    "2:5: E5007: cannot read or write 'scans': Folder cancelled",
  );
  await grant("first", 237);
  await doc.press("Enter");
  await expectOutput("Ran one command");
  await type('load "pulse.csv" from=scans into=root.first\nroot.first.x[0]');
  await doc.press("Enter");
  await expectOutput("237");
  await grant("editor");
  // Persist the valid procedure, reopen it while an invalid draft of the
  // same name is open, and decline replacing the new project's definition.
  await button("Project").click();
  await button("Save project").click();
  await page.locator(".notice").filter({ hasText: "Saved editor" }).waitFor();
  await grant("replacement", 675);
  await button("Project").click();
  await button("Connect source scans").click();
  await page
    .locator(".notice")
    .filter({ hasText: "Source connected for this session: scans" })
    .waitFor();
  await type('load "pulse.csv" from=scans into=root.second\nroot.second.x[0]');
  await doc.press("Enter");
  await expectOutput("675");
  await grant("editor");
  await button("Project").click();
  await button("Open project").click();
  await page.locator(".notice").filter({ hasText: "Opened editor" }).waitFor();
  await tab("functions.figf •").click();
  assert.match(await doc.innerText(), /twice\(a\) = twice\(a\)/);
  await type("fn twice(a) = 0");
  let confirmation;
  page.once("dialog", async (dialog) => {
    confirmation = dialog.message();
    await dialog.dismiss();
  });
  await button("Save functions").click();
  assert.match(confirmation, /Replace functions.figf/);
  await tab("Command line").click();
  await type("twice(4)");
  await doc.press("Enter");
  await expectOutput("8");
  const picker = page.getByLabel("Open script or function file");
  await picker.setInputFiles({
    name: "probe.figc",
    mimeType: "text/plain",
    buffer: Buffer.from("/// Probe\r\ntwice(5)\r\n"),
  });
  await tab("probe.figc").waitFor();
  await button("Run script").click();
  await expectOutput("10");
  await picker.setInputFiles({
    name: "extra.figf",
    mimeType: "text/plain",
    buffer: Buffer.from("fn four(x) = twice(twice(x))"),
  });
  await tab("extra.figf").waitFor();
  await button("Save functions").click();
  await expectOutput("Functions active");
  await tab("Command line").click();
  await type("four(3)");
  await doc.press("Enter");
  await expectOutput("12");
  await page.getByLabel("Data file", { exact: true }).setInputFiles({
    name: "synthetic.csv",
    mimeType: "text/csv",
    buffer: Buffer.from("time,energy,z\n0,1,\n1,4,\n"),
  });
  await page.locator(".recall").filter({ hasText: "synthetic.csv" }).waitFor();
  await type("four(4)");
  await page.locator(".command-errors").filter({ hasText: "E3001" }).waitFor();
  await type("energy[1]");
  await doc.press("Enter");
  await expectOutput("4");
  const series = page.getByLabel("Y series z");
  assert.equal(await series.isDisabled(), true);
  await type("z[0] = 7");
  await doc.press("Enter");
  await expectOutput("Ran one command");
  assert.equal(await series.isEnabled(), true);
  await page.locator(".column-panel").filter({ hasText: "Min 7" }).waitFor();
  await type("array z = [8]");
  await doc.press("Enter");
  await page.locator(".column-panel").waitFor({ state: "hidden" });
  await button("Undo").click();
  await page.locator(".column-panel").filter({ hasText: "Min 7" }).waitFor();
  await button("Redo").click();
  await page.locator(".column-panel").waitFor({ state: "hidden" });
  await page.getByLabel("Data file", { exact: true }).setInputFiles({
    name: "dates.csv",
    mimeType: "text/csv",
    buffer: Buffer.from(
      "x,y,when\n0,1,2024-01-01 00:00:00\n1,2,2024-01-02 00:00:00\n",
    ),
  });
  await page.locator(".recall").filter({ hasText: "dates.csv" }).waitFor();
  await type("when[1] = 1e14");
  await doc.press("Enter");
  await expectOutput("Ran one command");
  await page.locator(".recall").filter({ hasText: "when[1]" }).waitFor();
  await page
    .locator(".column-panel")
    .filter({ hasText: "100000000000000" })
    .waitFor();
  assert.deepEqual(errors, []);
  console.log("Command editor workflows passed");
} catch (error) {
  if (current)
    console.error(
      (await current.locator(".notice, .error, .commands").allInnerTexts())
        .join("")
        .slice(0, 900),
    );
  throw error;
} finally {
  await browser?.close();
  await server?.close();
}
