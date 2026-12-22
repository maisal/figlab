// Tie the live site to the exact Vite build that passed the browser test.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { appendFile, readFile, readdir, writeFile } from "node:fs/promises";
import { relative, resolve, sep } from "node:path";

const revision = process.env.GITHUB_SHA;
assert.match(revision, /^[a-f0-9]{40}$/);
const hash = (data) => createHash("sha256").update(data).digest("hex");

async function prepare() {
  const dist = resolve("web/dist");
  const files = Object.create(null);
  for (const entry of await readdir(dist, {
    recursive: true,
    withFileTypes: true,
  })) {
    // The Pages upload action follows links. Only publish regular build files.
    assert.ok(entry.isFile() || entry.isDirectory(), entry.name);
    const path = resolve(entry.parentPath, entry.name);
    const parts = relative(dist, path).split(sep);
    if (parts.some((part) => part.startsWith("."))) continue;
    const name = parts.join("/");
    if (entry.isFile() && name !== "revision.json") {
      files[name] = hash(await readFile(path));
    }
  }
  const manifest = JSON.parse(
    await readFile(resolve(dist, ".vite/manifest.json")),
  );
  function asset(name) {
    assert.ok(files[name], `missing Pages asset: ${name}`);
  }
  for (const name of [
    "index.html",
    "reference.html",
    "THIRD-PARTY-NOTICES.html",
    "fonts/Arimo-Regular.ttf",
    "fonts/OFL.txt",
  ]) {
    asset(name);
  }
  for (const key of [
    "index.html",
    "wasm/compute_bg.wasm",
    "wasm/render_bg.wasm",
    "wasm/lang_bg.wasm",
    "src/compute.worker.ts",
    "src/language.worker.ts",
  ]) {
    // Vite keys worker entries by generated path. Their source name stays stable.
    const entry =
      key.endsWith(".worker.ts")
        ? Object.values(manifest).find((item) => item?.src === key)
        : manifest[key];
    assert.ok(
      typeof entry?.file === "string" && entry.file,
      `missing Vite manifest entry: ${key}`,
    );
    asset(entry.file);
  }
  const record = JSON.stringify({ revision, files }, null, 2) + "\n";
  await writeFile(resolve(dist, "revision.json"), record);
  const digest = hash(record);
  console.log("revision.json SHA-256", digest);
  if (process.env.GITHUB_OUTPUT)
    await appendFile(process.env.GITHUB_OUTPUT, `digest=${digest}\n`);
}

async function verify() {
  const base = new URL(process.env.FIGLAB_URL);
  assert.equal(base.pathname, "/figlab/");
  async function get(name) {
    const url = new URL(name === "index.html" ? "./" : name, base);
    assert.ok(url.href.startsWith(base.href), url.href);
    const response = await fetch(url, {
      redirect: "error",
      signal: AbortSignal.timeout(15000),
    });
    assert.equal(response.status, 200, url.href);
    if (name.endsWith(".wasm")) {
      const type = response.headers.get("content-type") ?? "";
      assert.equal(
        type.split(";", 1)[0].trim().toLowerCase(),
        "application/wasm",
        `wrong wasm content type for ${name}: ${type}`,
      );
    }
    return Buffer.from(await response.arrayBuffer());
  }
  const record = await get("revision.json");
  assert.equal(
    hash(record),
    process.env.PAGES_DIGEST,
    "expected the tested revision.json",
  );
  const site = JSON.parse(record);
  assert.equal(site.revision, revision);
  assert.ok(
    site.files["THIRD-PARTY-NOTICES.html"],
    "missing third-party notices",
  );
  for (const [name, digest] of Object.entries(site.files)) {
    assert.equal(hash(await get(name)), digest, name);
    console.log("Verified", name, digest);
  }
}

switch (process.argv[2]) {
  case "prepare":
    await prepare();
    break;
  case "verify":
    await verify();
    break;
  default:
    throw new Error("usage: node tools/check-pages.mjs prepare|verify");
}
