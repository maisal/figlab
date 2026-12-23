// Test the published source itself. Preserve the spelling inside each fence.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

function examples(name) {
  const path = join("docs", name + ".md");
  const lines = readFileSync(path, "utf8").split("\n");
  const blocks = [];
  for (let i = 0; i < lines.length; i++) {
    const opening = /^```(figc|figf)\r?$/.exec(lines[i]);
    if (!opening) continue;
    const line = i + 1;
    const doc = path + " line " + line;
    const start = ++i;
    while (i < lines.length && !/^```\r?$/.test(lines[i])) i++;
    assert.ok(i < lines.length && i > start, doc + " needs a complete example");
    blocks.push({ doc, line, ext: opening[1], code: lines.slice(start, i).join("\n") + "\n" });
  }
  assert.ok(blocks.length > 0, path + " has no marked language examples");
  return blocks;
}

export function checkExamples(target, check) {
  const dir = mkdtempSync(join(target, "doc-examples-"));
  try {
    const scripts = [];
    function add(base, block, expect) {
      const source = base + "." + block.ext;
      const expected = JSON.stringify({ doc: block.doc, errors: [], ...expect });
      writeFileSync(source, block.code);
      writeFileSync(base + ".expected.json", expected);
      scripts.push([source, Buffer.from(expected)]);
    }
    for (const name of ["language", "spec"]) {
      for (const block of examples(name)) {
        add(join(dir, name + "-" + block.line), block, { mode: "check" });
      }
    }

    // Only the runnable example sees these procedure files.
    const functions = examples("functions");
    assert.deepEqual(functions.map((b) => b.ext), ["figf", "figc"]);
    const project = join(dir, "functions");
    const procedures = join(project, "inputs", "procedures");
    mkdirSync(procedures, { recursive: true });
    writeFileSync(join(procedures, "background.figf"), functions[0].code);
    add(join(project, "example"), functions[1], {
      mode: "run", outputs: [], log: ["7", "[3, 4]"],
    });

    const output = execFileSync(join(target, "release", "figlab"), ["test", dir], { encoding: "utf8" });
    assert.equal(output.trim(), scripts.length + " passed, 0 failed");
    for (const [path, expected] of scripts) check(path, expected);
    console.log(scripts.length + " documentation examples checked on native and wasm");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
