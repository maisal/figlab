// Compare the shipping project module with the CLI, independently of the
// conformance test module. Each replay starts with only its source files.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import {
  FunctionFiles,
  FunctionSession,
  Samples,
  initSync,
} from "../web/wasm/projects.js";

const target = resolve(process.env.CARGO_TARGET_DIR || "target");
const cli = join(
  target,
  "release",
  process.platform === "win32" ? "figlab.exe" : "figlab",
);
const native = (...args) => execFileSync(cli, args, { encoding: "utf8" });
const { entries } = JSON.parse(readFileSync("spec/commands.json", "utf8"));
initSync({ module: readFileSync("web/wasm/projects_bg.wasm") });

function failure(...args) {
  const result = spawnSync(cli, args, { encoding: "utf8" });
  if (result.error) throw result.error;
  assert.equal(result.status, 1, args.join(" "));
  assert.equal(result.stdout, "");
  return result.stderr.trimEnd();
}

function log(samples, text) {
  return JSON.parse(samples.command(text)).log;
}

function checkHelp() {
  assert.deepEqual(JSON.parse(native("help", "--json")), entries);
  assert.equal(
    new Set(entries.map((e) => e.name.toLowerCase())).size,
    entries.length,
  );
  const samples = Samples.blank();
  try {
    assert.deepEqual(log(samples, "help"), [native("help")]);
    for (const { name, doc } of entries) {
      const page = native("help", name);
      assert.ok(page.includes(doc), name);
      assert.deepEqual(log(samples, "help " + name), [page], name);
    }
  } finally {
    samples.free();
  }
}

// The catalog tests pin the signatures. Here, try to declare every name
// as a user function in an actual .figf file. Check all physical positions.
function checkNames(dir) {
  const file = "names.figf";
  const path = join(dir, file);
  const code =
    entries.map(({ name }) => "fn " + name + "(x) = x").join("\r\n") + "\r\n";
  writeFileSync(path, code);
  const expected = entries.map(({ kind }, i) => [
    i + 1,
    4,
    kind === "command" ? "E3004" : "E3013",
  ]);
  function positions(message) {
    return message.split(/\r?\n/).map((line) => {
      const match = /names\.figf:(\d+):(\d+): (E\d{4}): /.exec(line);
      assert.ok(match, line);
      return [Number(match[1]), Number(match[2]), match[3]];
    });
  }
  assert.deepEqual(positions(failure("check", path)), expected);
  const session = new FunctionSession();
  const files = new FunctionFiles();
  try {
    files.add(file, Buffer.from(code));
    assert.throws(
      () => session.replace(files),
      (error) => {
        assert.deepEqual(positions(error.message), expected);
        return true;
      },
    );
    assert.equal(session.index(), "[]");
  } finally {
    files.free();
    session.free();
  }
}

function checkModels(dir) {
  const path = join(dir, "formula.figc");
  const models = entries.filter((e) => e.kind === "model");
  let expressions = 0;
  for (const model of models) {
    const formulas = [model.body, ...(model.derived ?? []).map((d) => d.expr)];
    const commands = [
      "let x = 1.25",
      ...model.params.map((p, i) => "let " + p.name + " = " + (i + 1) * 0.25),
      ...formulas,
    ];
    const samples = Samples.blank();
    try {
      writeFileSync(path, commands.join("\n") + "\n");
      const results = commands.flatMap((command) => log(samples, command));
      assert.equal(results.length, formulas.length, model.name);
      for (const value of results)
        assert.ok(value && Number.isFinite(Number(value)), model.name);
      assert.equal(
        native("run", path, "--project", dir),
        results.join("\n") + "\n",
        model.name,
      );
      expressions += formulas.length;
    } finally {
      samples.free();
    }
  }
  assert.ok(models.length && expressions > models.length);
  console.log(
    expressions + " expressions matched across " + models.length + " models",
  );
}

const diagnostics = [
  ['// units\r\nlet x = "🚀" + unknown', "2:15: E3001"],
  ['// style\r\nplot g y label="🚀" style=bad', "2:26: E4005"],
  ["let x = 1 +\r\n    unknown", "2:5: E3001"],
  ["// logic\r\nlet x = 1 and 2 or 3", "2:17: E2004"],
  ['// number\r\nlet x = num("n/a")', "2:13: E5008"],
];

function checkDiagnostics(dir) {
  const path = join(dir, "error.figc");
  const samples = Samples.blank();
  try {
    for (const [text, expected] of diagnostics) {
      writeFileSync(path, text + "\r\n");
      const message = failure("run", path, "--project", dir);
      assert.ok(message.startsWith(path + ":" + expected + ": "), message);
      assert.throws(
        () => samples.command(text + "\r\n"),
        (error) => {
          assert.equal(path + ":" + error.message, message);
          return true;
        },
      );
    }
  } finally {
    samples.free();
  }
}

const replays = [
  ["bars", []],
  ["fit", ["first.svg", "second.svg"]],
  ["import", [], "imports/inputs/raw/pulse.csv"],
  ["paste", []],
  ["time", ["calendar.svg", "elapsed.svg"], "graphs/inputs/raw/times.csv"],
  ["view", ["fig1.svg"]],
];

function checkReplay(dir, name, outputs, input) {
  const root = join("tests", "lang");
  const file = "m4-replay-" + name + ".figc";
  const path = join(dir, file);
  const project = join(dir, name);
  mkdirSync(project);
  if (input) {
    const raw = join(project, "raw");
    mkdirSync(raw);
    copyFileSync(join(root, input), join(raw, input.split("/").at(-1)));
  }
  const source = readFileSync(
    join(root, "syntax", "accept", file),
    "utf8",
  ).replaceAll("\r\n", "\n");
  const windows = source.replaceAll("\n", "\r\n");
  writeFileSync(path, windows);
  native("fmt", path);
  native("fmt", path, "--check");
  const canonical = readFileSync(path, "utf8");
  assert.equal(canonical, source, file);
  const samples = Samples.blank();
  try {
    assert.equal(samples.history(windows), canonical, file);
    assert.equal(samples.history(canonical), canonical, file);
  } finally {
    samples.free();
  }

  const paths = () => readdirSync(project, { recursive: true }).sort();
  const snapshot = () =>
    paths().map((item) => {
      const full = join(project, item);
      const info = statSync(full, { bigint: true });
      return [item, info.mtimeNs, info.isFile() && readFileSync(full)];
    });
  const initial = snapshot();
  native("check", path, "--project", project);
  native("run", path, "--project", project, "--dry-run");
  assert.deepEqual(snapshot(), initial, file);
  native("run", path, "--project", project);
  assert.deepEqual(
    paths(),
    [...initial.map(([item]) => item), ...outputs].sort(),
    file,
  );
  for (const output of outputs)
    assert.match(readFileSync(join(project, output), "utf8"), /<svg\b/);
}

const { version } = JSON.parse(readFileSync("package.json", "utf8"));
assert.equal(native("--version").trim(), "figlab " + version);
const dir = mkdtempSync(join(tmpdir(), "figlab-m4-"));
try {
  checkHelp();
  checkNames(dir);
  console.log(
    entries.length + " help topics and reserved or conflicting names matched",
  );
  checkModels(dir);
  checkDiagnostics(dir);
  for (const args of replays) checkReplay(dir, ...args);
  console.log(
    diagnostics.length +
      " diagnostics and " +
      replays.length +
      " canonical replays passed",
  );
} finally {
  rmSync(dir, { recursive: true, force: true });
}
