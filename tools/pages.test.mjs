// Exercise the generated notices and the exact Pages input checked by CI.
import assert from "node:assert/strict";
import { execFile, execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { cp, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { promisify } from "node:util";

const notices = "THIRD-PARTY-NOTICES.html";

test("verify rejects a different wasm media type even when all bytes match", async (t) => {
  const revision = "b".repeat(40);
  const hash = (body) => createHash("sha256").update(body).digest("hex");
  const record = JSON.stringify({
    revision,
    files: { [notices]: hash("licenses"), "compute.wasm": hash("module") },
  });
  let type = "Application/Wasm; test=1";
  const server = createServer((req, res) => {
    switch (req.url) {
      case "/figlab/revision.json":
        return res.end(record);
      case "/figlab/" + notices:
        return res.end("licenses");
      case "/figlab/compute.wasm":
        res.setHeader("Content-Type", type);
        return res.end("module");
      default:
        res.writeHead(404);
        res.end();
    }
  });
  server.listen(0, "127.0.0.1");
  t.after(() => server.close());
  await once(server, "listening");
  const env = {
    ...process.env,
    GITHUB_SHA: revision,
    PAGES_DIGEST: hash(record),
    FIGLAB_URL: `http://127.0.0.1:${server.address().port}/figlab/`,
  };
  const verify = () =>
    promisify(execFile)(process.execPath, ["tools/check-pages.mjs", "verify"], {
      env,
    });
  await verify();
  for (type of ["application/wasm-binary", "application/wasm+foo"]) {
    await assert.rejects(verify(), /wrong wasm content type for compute\.wasm/);
  }
});

test("the build includes the Rust, production npm and bundled font notices", async () => {
  const html = await readFile(join("web/dist", notices), "utf8");
  for (const name of [
    "wasm-bindgen",
    "nalgebra",
    "num-traits",
    "harfrust",
    "skrifa",
    "preact",
    "@preact/signals",
    "@preact/signals-core",
  ]) {
    assert.ok(html.includes(name + " "), name);
  }
  assert.match(html, /rust-lang\/libm as a whole/);
  assert.match(html, /levenberg-marquardt 0\.15\.0 \(MIT\)/);
  assert.match(html, /Copyright \(c\) 2020 rust-cv/);
  assert.match(html, /Minpack Copyright Notice \(1999\) University of Chicago/);
  assert.match(
    html,
    /This product includes software developed by the University of Chicago, as Operator of Argonne National Laboratory\./,
  );
  assert.match(html, /POSSIBILITY OF SUCH LOSS OR DAMAGES/);
  assert.match(html, /Copyright .*Jason Miller/);
  assert.match(html, /Copyright .*Preact Team/);
  assert.match(html, /Arimo Regular \(OFL-1.1\)/);
  assert.match(html, /The Arimo Project Authors/);
  assert.match(html, /SIL OPEN FONT LICENSE/);
  assert.doesNotMatch(
    html,
    /<copyright holders>|&lt;copyright holders&gt;|playwright|node_modules/,
  );
});

test("Pages records public assets and refuses incomplete builds", async (t) => {
  const cwd = await mkdtemp(join(tmpdir(), "figlab-pages-"));
  t.after(() => rm(cwd, { recursive: true, force: true }));
  const dist = join(cwd, "web/dist");
  await cp("web/dist", dist, { recursive: true });
  await mkdir(join(dist, "assets/.cache"));
  await writeFile(join(dist, "assets/.cache/test"), "ignore");
  await writeFile(join(dist, "fonts/.test"), "ignore");
  const revision = "a".repeat(40);
  function prepare() {
    execFileSync(
      process.execPath,
      [resolve("tools/check-pages.mjs"), "prepare"],
      {
        cwd,
        env: { ...process.env, GITHUB_SHA: revision, GITHUB_OUTPUT: "" },
        stdio: "pipe",
      },
    );
  }

  prepare();
  const record = JSON.parse(await readFile(join(dist, "revision.json")));
  assert.equal(record.revision, revision);
  assert.match(record.files["reference.html"], /^[a-f0-9]{64}$/);
  assert.match(record.files[notices], /^[a-f0-9]{64}$/);
  assert.equal(
    Object.keys(record.files).some((name) => /(^|\/)\./.test(name)),
    false,
  );
  const manifest = join(dist, ".vite/manifest.json");
  const entries = JSON.parse(await readFile(manifest));
  for (const key of [
    "index.html",
    "wasm/compute_bg.wasm",
    "wasm/render_bg.wasm",
    "wasm/lang_bg.wasm",
  ]) {
    const copy = { ...entries };
    delete copy[key];
    await writeFile(manifest, JSON.stringify(copy));
    assert.throws(prepare, (err) =>
      err.message.includes("missing Vite manifest entry: " + key),
    );
  }
  for (const source of ["src/compute.worker.ts", "src/language.worker.ts"]) {
    const worker = Object.keys(entries).find(
      (key) => entries[key].src === source,
    );
    assert.ok(worker);
    const withoutWorker = { ...entries };
    delete withoutWorker[worker];
    await writeFile(manifest, JSON.stringify(withoutWorker));
    assert.throws(prepare, (err) =>
      err.message.includes("missing Vite manifest entry: " + source),
    );
  }
  await writeFile(manifest, JSON.stringify(entries));
  await rm(join(dist, notices));
  assert.throws(prepare, /missing Pages asset: THIRD-PARTY-NOTICES.html/);
});
