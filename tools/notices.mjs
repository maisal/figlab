// Build one static page from the installed packages and the bundled font.
// Keep paths and other local build metadata out of the published file.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

function report(tool, args) {
  return JSON.parse(execFileSync(tool, args, { encoding: "utf8", maxBuffer: 16 * 1024 * 1024 }));
}

function escape(text) {
  return text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
}

function notice(packages, license, text) {
  assert.ok(text.trim(), `Empty license for ${packages}`);
  return `<h3>${escape(packages)} (${escape(license)})</h3>\n<pre>${escape(text)}</pre>`;
}

function rustNotices() {
  const { crates, licenses } = report("cargo", [
    "about",
    "generate",
    "--config",
    "about.toml",
    "--workspace",
    "--target",
    "wasm32-unknown-unknown",
    "--frozen",
    "--fail",
    "--format",
    "json",
  ]);
  const result = [];
  const included = new Set();
  for (const { used_by, id, text, source_path } of licenses) {
    const packages = [];
    for (const { crate } of used_by) {
      if (!crate.source) continue; // Workspace packages belong to figlab.
      const label = `${crate.name} ${crate.version}`;
      included.add(crate.id);
      if (source_path) {
        packages.push(label);
      } else {
        // cargo-about can substitute a generic SPDX template. Use the actual
        // shipped text, including libm's notices for individual source files.
        const file = { "libm MIT": "LICENSE.txt", "ryu Apache-2.0": "LICENSE-APACHE" }[
          `${crate.name} ${id}`
        ];
        assert.ok(file, `No packaged license selected for ${label} (${id})`);
        const path = join(dirname(crate.manifest_path), file);
        result.push(notice(label, id, readFileSync(path, "utf8")));
      }
    }
    if (packages.length) result.push(notice(packages.sort().join(", "), id, text));
  }
  for (const { package: pkg } of crates) {
    if (pkg.source) assert.ok(included.has(pkg.id), `Missing notice for ${pkg.name}`);
  }
  assert.ok(result.length, "No Rust notices");
  return result.sort().join("\n");
}

function npmNotices() {
  const licenses = report("pnpm", ["licenses", "list", "--prod", "--json"]);
  const result = new Set();
  for (const [license, packages] of Object.entries(licenses)) {
    for (const { name, paths } of packages) {
      assert.ok(paths.length, `Missing npm package ${name}`);
      for (const path of paths) {
        const pkg = JSON.parse(readFileSync(join(path, "package.json")));
        assert.equal(pkg.name, name);
        const text = readFileSync(join(path, "LICENSE"), "utf8");
        result.add(notice(`${name} ${pkg.version}`, license, text));
      }
    }
  }
  assert.ok(result.size, "No npm notices");
  return [...result].sort().join("\n");
}

const html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Third-party notices · figlab</title>
<style>
body { max-width: 76ch; margin: 2rem auto; padding: 0 1rem; font: 1rem/1.5 system-ui, sans-serif; color: #142b29 }
h2 { color: #006957; border-top: 1px solid #dfe6e3; padding-top: 1rem }
pre { font: inherit; white-space: pre-wrap; overflow-wrap: anywhere }
</style>
</head>
<body>
<h1>Third-party notices</h1>
<h2>Rust crates</h2>
${rustNotices()}
<h2>Fitting solver</h2>
<p>This product includes software developed by the University of Chicago, as Operator of Argonne National Laboratory.</p>
${notice("levenberg-marquardt 0.15.0", "MIT", readFileSync("crates/figlab-core/src/fit/lm/MIT.txt", "utf8"))}
${notice("MINPACK", "Minpack", readFileSync("crates/figlab-core/src/fit/lm/Minpack.txt", "utf8"))}
<h2>npm packages</h2>
${npmNotices()}
<h2>Fonts</h2>
${notice("Arimo Regular", "OFL-1.1", readFileSync("web/public/fonts/OFL.txt", "utf8"))}
</body>
</html>
`;
writeFileSync("web/public/THIRD-PARTY-NOTICES.html", html);
