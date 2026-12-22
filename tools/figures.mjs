// Run the same two M2 exports on a native host or in the built wasm modules.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { endianness } from "node:os";
import { join } from "node:path";

const fixtures = "tests/figures/m2";
const reference = join(fixtures, "expected.svg");
const cases = { figure: "utf8_bom.csv", gaps: "missing_values.csv" };
const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");

function native(name, file, data, dir) {
  const bin = join(process.env.CARGO_TARGET_DIR || "target", "release");
  const project = mkdtempSync(join(dir, "project-"));
  try {
    mkdirSync(join(project, "raw"));
    writeFileSync(join(project, "raw", file), data);
    execFileSync(join(bin, "figlab"), ["run", join(fixtures, name + ".figc"), "--project", project]);
    const svg = readFileSync(join(project, "fig1.svg"));
    const points = execFileSync(join(bin, "examples", "figure_points"), [], { input: data });
    return { svg, points };
  } finally {
    rmSync(project, { recursive: true, force: true });
  }
}

async function loadWasm() {
  assert.equal(endianness(), "LE", "the hash uses little-endian f64 bytes");
  const dist = new URL("../web/dist/", import.meta.url);
  const manifest = JSON.parse(readFileSync(new URL(".vite/manifest.json", dist)));
  const asset = (name) => new URL(manifest["wasm/" + name].file, dist);
  const compute = await import(asset("compute.js"));
  const render = await import(asset("render.js"));
  const { memory } = await compute.default({ module_or_path: readFileSync(asset("compute_bg.wasm")) });
  await render.default({ module_or_path: readFileSync(asset("render_bg.wasm")) });
  const renderer = new render.Renderer(readFileSync(new URL("fonts/Arimo-Regular.ttf", dist)));
  return (_name, file, data) => {
    const input = new compute.CsvInput(data.length);
    new Uint8Array(memory.buffer, input.address(), data.length).set(data);
    const samples = input.finish(file, 0n);
    try {
      const [horizontal, vertical] = JSON.parse(samples.summary()).columns;
      const created = render.apply_operation("[]", samples.create_graph(horizontal.name, false, false));
      const [graph] = JSON.parse(render.apply_operation(created, samples.add_trace(horizontal.name, vertical.name, 0)));
      const json = JSON.stringify(graph);
      const [{ x, y }] = graph.traces;
      const values = samples.points(JSON.stringify([[x, y]]), new Uint32Array(1), 0, render.plot_width(json));
      const points = Buffer.from(values.buffer, values.byteOffset, values.byteLength);
      const svg = Buffer.from(renderer.export_svg(json, values));
      return { svg, points };
    } finally {
      samples.free();
    }
  };
}

export function prepareResults(dir) {
  mkdirSync(dir, { recursive: true });
  for (const file of ["hashes.json", "figure.diff"]) {
    rmSync(join(dir, file), { force: true });
  }
}

export function compareReference(dir) {
  const actual = join(dir, "figure.svg");
  if (readFileSync(reference).equals(readFileSync(actual))) return;
  const diff = spawnSync("diff", ["-u", reference, actual], { encoding: "utf8" });
  const path = join(dir, "figure.diff");
  writeFileSync(path, diff.stdout || diff.error?.message || diff.stderr);
  throw Error(`SVG differs from ${reference}. See ${actual} and ${path}`);
}

// The two small fixtures have one sample per occupied export column.
// The four missing values include a trailing gap, with no line after it.
export function checkSamples(name, data, points, svg) {
  const rows = data.toString().trimEnd().split(/\r?\n/).slice(1);
  const gaps = name === "gaps" ? [5, 11, 17, 23] : [];
  assert.equal(rows.length, name === "gaps" ? 24 : 20);
  assert.equal(points.length, rows.length * 16);
  for (const [i, row] of rows.entries()) {
    const pair = [points.readDoubleLE(16 * i), points.readDoubleLE(16 * i + 8)];
    const expected = gaps.includes(i) ? [NaN, NaN] : row.split(",").map(Number);
    assert.deepEqual(pair, expected, `${name} sample ${i}`);
  }
  const paths = [...svg.toString().matchAll(/<path class="trace"[^>]* d="([^"]+)"/g)];
  const lengths = paths.map(([, d]) => {
    assert.match(d, /^M[-0-9.e+]+ [-0-9.e+]+(?: L[-0-9.e+]+ [-0-9.e+]+)*$/);
    return d.split(" L").length;
  });
  assert.deepEqual(lengths, name === "gaps" ? [5, 5, 5, 5] : [20], `${name} line segments`);
}

if (import.meta.main) {
  const platform = process.argv[2];
  assert.ok(["native", "wasm"].includes(platform), "expected native or wasm");
  const dir = join("target/figures", platform);
  prepareResults(dir);
  const run = platform === "native" ? native : await loadWasm();
  assert.deepEqual(readFileSync(join(fixtures, "figure.figc")), readFileSync("tests/lang/m2/figure.figc"));
  const hashes = {};
  for (const [name, file] of Object.entries(cases)) {
    const data = readFileSync(join("tests/import", file));
    const { svg, points } = run(name, file, data, dir);
    writeFileSync(join(dir, name + ".svg"), svg);
    writeFileSync(join(dir, name + ".f64le"), points);
    if (name === "figure") compareReference(dir);
    checkSamples(name, data, points, svg);
    hashes[name] = { numeric: sha256(points), svg: sha256(svg) };
  }
  writeFileSync(join(dir, "hashes.json"), JSON.stringify(hashes) + "\n");
  console.log(platform, hashes);
}
