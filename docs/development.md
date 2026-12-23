# figlab Development Process (draft)

- Purpose: the repository layout, workflow, and automation for implementing figlab with GitHub (public repository) and Jujutsu (jj).
- Related documents: draft.md (requirements), spec.md (specification), language.md (command language definition)
- Status: Draft. Points that need the owner's confirmation are marked **[To confirm]** and collected in Section 11. jj commands are written for jj 0.46. Steps 1 to 4 of Section 10 are done, and step 5 is done up to the start of `figlab-lang` (roadmap.md M0).

## 1. Principles

1. **main always works.** Every change to main goes through a PR. Only changes that pass CI are merged. Everything on main is published to GitHub Pages as is.
2. **All local work is done with jj.** Small changes are stacked, and each is submitted as a PR. History is rewritten freely with jj (split, squash, reorder) before submitting.
3. **Specification first, implementation second.** To change behavior, change spec.md, language.md, `commands.json`, and the tests first (or in the same PR).
4. **People and AI verify the same way.** Locally with `mise run check`; on GitHub, CI runs the same checks. jj does not run Git hooks (pre-commit, etc.), so hooks are not relied on.
5. **The repository is public.** No secrets. Test data is limited to data that may be published.
6. **Everything in the repository is written in plain English.** This covers documents, code comments, rustdoc, docstrings, commit messages, and Issue and PR text (6.4, 6.5).

## 2. Repository layout

A single repository (monorepo) holds the Rust crates, the web app, the documents, and the tests.

```
figlab/
├── README.md              overview, usage, license and contribution terms (6.6)
├── LICENSE-MIT            MIT license text (6.6)
├── LICENSE-APACHE         Apache License 2.0 text (6.6)
├── SECURITY.md            how to report vulnerabilities
├── AGENTS.md              working rules for AI agents (Section 8)
├── CLAUDE.md              a single line that imports AGENTS.md
├── .claude/settings.json  Claude Code project settings (6.1)
├── .claude/agents/        Claude Code subagents (Section 8)
├── docs/
│   ├── draft.md           requirements
│   ├── spec.md            specification
│   ├── draw-data.md       versioned format shared by Rust and TypeScript
│   ├── fonts.md           bundled font source, preparation and checksums
│   ├── language.md        command language definition
│   ├── development.md     this document
│   ├── roadmap.md         order of work up to the MVP
│   └── adr/               architecture decision records (ADR, 6.3)
├── spec/                  machine-readable definitions (part of the formal language definition)
│   ├── commands.json      definitions of commands, functions, and fit models
│   ├── errors.json        list of error codes
│   └── schema/            JSON Schemas for the two files above, graphs and graph operations
├── crates/                Rust
│   ├── figlab-core/       arrays, coordinates, arithmetic, fitting (no I/O)
│   ├── figlab-lang/       lexing, parsing, checking, canonical formatting (reads spec/commands.json at build time)
│   ├── figlab-runner/     ordered command execution for the compute worker and CLI
│   ├── figlab-io/         CSV detection and import, .npy, project storage format
│   ├── figlab-graph/      graph model and graph operations: check, apply, inverse (ADR 0016)
│   ├── figlab-draw/       draw data types and encoder, shared by render and export (no font libraries)
│   ├── figlab-render/     layout, text measurement, building the draw data, SVG export (spec.md 9.1)
│   ├── figlab-export-pdf/ PDF export from the draw data and the font bytes
│   ├── figlab-export-png/ PNG export: rasterizing and PNG encoding
│   ├── figlab-wasm-*/     boundaries with the browser, one package per wasm module (see below)
│   ├── figlab-lsp/        LSP language server (v1)
│   └── figlab-cli/        the `figlab` command (links all of the above into one native binary)
├── web/                   TypeScript + Vite (UI, screen drawing, file I/O)
│   ├── src/
│   ├── public/fonts/      Arimo Regular and its license
│   ├── wasm/              generated loaders, type declarations, and optimized wasm files
│   └── e2e/               Playwright tests
├── tests/
│   ├── lang/              language conformance tests (.figc and expected results)
│   ├── numeric/           numerical verification (NIST StRD, etc.)
│   ├── graph/             shared examples for Rust and TypeScript graph tests
│   ├── import/            test files for import detection (sources and licenses listed in README)
│   └── figures/           acceptance figures (data, specs, reference PDFs, scripts, expected SVG/PNG)
├── fuzz/                  fuzzing of the parser and CSV detection
├── experiments/           independent experiments (experiments/README.md)
├── .github/               workflows, Issue and PR templates, etc. (Section 5)
├── Cargo.toml             Rust workspace
├── clippy.toml            forbids the standard float functions, for bit-identical results (language.md 10.2)
├── deny.toml              allowed licenses and sources of Rust dependencies (cargo-deny, 6.6)
├── about.toml             settings for the third-party license notices (cargo-about, 6.6)
├── package.json           web dependencies and scripts (pnpm)
├── pnpm-lock.yaml         exact versions of the npm packages
├── eslint.config.js       lint settings for web/
├── mise.toml              pinned tool versions and task definitions (Section 3)
├── mise-tasks/            longer tasks as scripts (3.2)
├── tools/
│   ├── check-font-features.sh   native and wasm font dependencies (ADR 0010)
│   ├── check-spec.mjs           checks of spec/ and test fixtures (check:lang)
│   ├── check-npm-licenses.mjs   npm license check (6.6)
│   └── jj-repo-config.toml      jj repository config template (4.1)
└── .gitignore             ignores local/ (personal, untracked files) and mise.local.toml
```

- The cores of computation, language, and rendering all live in Rust crates; the `figlab-wasm-*` packages (browser) and `figlab-cli` (command line) are thin entry points. This makes it possible to verify with Rust tests alone that the browser and the command line give the same results.
- The browser loads five wasm modules (spec.md 4.1, ADR 0013). One Cargo package builds one wasm module (a `cdylib`), so each module has its own boundary package. A package links only the crates its module needs:

  | wasm module | Loaded | Boundary package | Links |
  |---|---|---|---|
  | compute | at startup, in the compute worker | `figlab-wasm-compute` | `figlab-core`, `figlab-io`, `figlab-runner` (including `figlab-lang`), `figlab-graph` (the operation types it sends) |
  | render | at startup, on the main thread | `figlab-wasm-render` | `figlab-render`, `figlab-graph`, `figlab-draw` |
  | language service | at startup, in the language service worker | `figlab-wasm-lang` | `figlab-lang` (uses `figlab-core` for names and `figlab-graph` for length literals) |
  | export-pdf | the first time the user exports PDF | `figlab-wasm-export-pdf` | `figlab-export-pdf`, `figlab-draw` |
  | export-png | the first time the user exports PNG | `figlab-wasm-export-png` | `figlab-export-png`, `figlab-draw` |

  - The [draw data types](draw-data.md) are in `figlab-draw`, which has no font libraries. So the export modules do not link the shaping libraries.
  - `figlab-render` pins harfrust and skrifa. `mise run check:rust` checks the resolved features on native and wasm. Both libraries and read-fonts must use only `libm` (ADR 0010).
  - M2 builds compute and render. M4 adds the language service. Each package links the crates in its row as their features land.
- The JSON files in `spec/` are read by the parser, completion, help, and the web reference. Changing them updates everything.

### 2.1 Web UI

Use Preact 10 with `@preact/signals` ([ADR 0014](adr/0014-ui-framework.md)).
Import components and types from `preact` and hooks from `preact/hooks`.
Use `onInput` for text fields. Give lengths in inline styles explicit units, such as `"12px"`.

Keep each independent part of the shared state in its own `signal`.
Use `computed` to derive values from those signals.
For example, changing the editor text should leave the graph drawing code idle.
Keep Canvas and WebGL drawing outside the components.

Run `mise run check:web` to type check, lint, format check and test the web app.
The type and hook rules cover both `.ts` and `.tsx` files.
Use the Vitest `happy-dom` environment for component tests that need a DOM.
Use Playwright for tests that need browser layout.

### 2.2 Browser plots in M2

Call [`createPlotBridge()`](../web/src/bridge.ts) once. Call `dispose()` when the page no longer needs it.
The bridge starts [the compute worker](../web/src/compute.worker.ts) and loads the render module and Arimo.
[The messages](../web/src/messages.ts) carry a request ID. Graph replies also identify the step within a drop.

- `open(file)` sends the dropped `File` directly to the worker.
  The worker reads 1 MiB slices into one allocation in compute memory.
  Once the file is complete, `figlab-io` imports the columns into a new store.
  The worker sends `createGraph` and waits for a reply before sending `addTrace`.
  The render module applies each operation to a fresh model on the main thread ([ADR 0016](adr/0016-graph-operations-in-rust.md)).
  Only after both succeed do the store and graph replace the previous plot. The caller gets a snapshot.
  A failed drop rejects any draws and exports queued behind it up to the next drop.
  After the queue drains, the caller can draw or export the previous plot.
  A single draw or export failure leaves later requests in the queue, even if the paint callback throws.
  A worker crash closes the bridge. If the browser supplies no reason, the bridge reports "Compute worker failed".
- `draw(widthPx, paint)` requests the plot width in device pixels, excluding margins.
  `svg()` makes a separate request for the physical width at 1200 dpi.
  Both send array paths to the worker. It selects points with the same code as the CLI.
  The compute binding copies the selected xy pairs into a `Float64Array`.
  The worker transfers its buffer. The render binding copies those pairs into render memory ([ADR 0012](adr/0012-data-transfer-between-workers.md)).
  For screen drawing, use the [draw data](draw-data.md) view only inside the synchronous `paint` callback.
  The bridge makes a new view for every draw because a wasm allocation can detach earlier views.

CSV errors use the CLI codes and messages without a script position.
For example, duplicate names in the **Column names** field give E3008.
With that field blank, Quick Plot assigns separate names to repeated source labels (spec.md 10).
The browser reports E5007 with the dropped file name and the reason for a read or format failure.
This also covers files with fewer than two columns, descending x values, invalid plot resolutions and invalid horizontal view ranges.
A missing array gives E3001. A mismatch between the x and y lengths gives E5003.

### 2.3 Language service in M4

Call [`createLanguageBridge()`](../web/src/language-bridge.ts) for the active editor.
The bridge starts [a separate worker](../web/src/language.worker.ts) with `figlab-wasm-lang`.
Quick Plot can run without the bridge. The [Commands panel](../web/src/editor.tsx)
loads CodeMirror 6 on demand. The prompt, script and function tabs use one
language worker. [The view](../web/src/editor-view.tsx) converts UTF-16
offsets to physical positions. Switching tabs destroys the old view and
keeps its buffer. Ignore replies for stale documents or project revisions.

After an accepted edit, request `editor()` from the plot bridge. This
reads the canonical history and the active procedure text for the panel.
It combines the compute worker's name index with the displayed graph's
trace names. Only the index goes to the language service. The service can
still inspect the active document during a fit. Opening a file or another
project clears source grants and switches to a fresh index.

- Use `replaceIndex(revision, index)` after a change of project or folder.
  Start at revision 1. Send a complete snapshot and increase the revision even when switching back to an earlier project.
  Older revisions and duplicates have no effect.
  Use absolute paths such as `root.scan.signal` and the current folder path.
  Include one size and one flag for set coordinates per dimension.
  [Saved functions](functions.md) have global names, ordered lists of inputs and parameters, and plain text help.
  List source names in `sources`. Map each graph name to its trace names in `graphs`.
  Omit a registry when it is unknown. Send `[]` or `{}` when it is known to be empty.
  Use `replaceIndex(revision, undefined)` to check files without a project again.
  The bridge copies only the [metadata fields](../web/src/language-messages.ts) before posting the snapshot.
- Use `inspect({kind, source, cursor}, signal)` for the active document.
  Set `kind` to `figc` or `figf`. Omit the cursor for highlighting and diagnostics alone.
  Cursor positions, tokens, diagnostics and completion ranges use one-based physical lines and Unicode code points.
  Skip the initial BOM. End columns are exclusive. Completion replaces the range on the cursor line.
- A new inspection, a newer index or an aborted signal rejects the pending request with `AbortError`.
  A synchronous wasm call can finish in the worker. The bridge checks the request ID and index revision before accepting a reply.
  Call `dispose()` to close this bridge. The compute worker keeps running.

[Editor analysis](../crates/figlab-lang/src/service.rs) retains tokens and comments even on broken lines.
It passes the same logical lines to the parser.
It checks [commands](checker.md) or [function definitions](checker.md#pure-functions) according to the file kind.
The worker uses the [web catalog](../web/src/catalog.ts) and the index for completion and hover.
It resolves nested folder loops from the outer loop inward.
It looks up `from` in the source registry. A trace name belongs to the graph named by the first argument.
An array can have the same name as a graph or a trace.
The checker captures source, graph and trace names before the active statement.
Completion and hover see changes from earlier commands that passed their checks.
For example, `unplot g signal` removes `signal` from later suggestions in this file.
An incomplete last command in a loop still sees the names in that body.
Before the user types `end`, completion and hover can use earlier declarations in the open loop.
Diagnostics still report E1010 and follow the same rules as the native checker.
For an empty or invalid loop, the checker discards those changes at `end`.
The worker keeps the project's original index for the next inspection.
Completion keeps the option being edited and excludes other keys already used in the statement.
It offers the view options for `axis g both` and the individual axis options for `axis g bottom`.
It excludes calendar time on a log axis and overlays on indexed traces.
For bars, a `vs` column allows `group` or `stack`. A single column allows `count` or `histogram`.
Only a histogram can use `bins`.
Only the outer keys of `init` and `bounds` and the names in `fix` refer to fit parameters.
A call inside a parameter value can use an array with the same name.
Array options accept both functions and matching names.
After `points=10..`, completion offers an upper bound or the next unused option.
The `help` command also lists indexed user functions.
The checker uses the same metadata snapshot for name lookup and type checks.
The native and worker tests share [project cases](../crates/figlab-lang/tests/fixtures/semantic.json)
and [registry cases](../crates/figlab-lang/tests/fixtures/registries.json).
The registry cases also compare diagnostic messages, including errors after a Unicode file name.
The external LSP server is planned for v1.

## 3. Development environment

### 3.1 Pinned tool versions (mise)

Tool versions and task definitions are both kept in mise's `mise.toml`. No separate task runner is used.

- The configuration file is the non-hidden `mise.toml` (mise's standard name, easy to find in a public repository).
- Personal settings (local paths, etc.) go in `mise.local.toml`, which is excluded by `.gitignore`.
- Versions are pinned down to the patch version. jj changes command options between versions (e.g. the destination of `jj rebase` changed from `-d` to `-o`), so pinning is especially important.
- To upgrade, upgrade everything together (`mise upgrade --bump`) and pass CI.
- The Rust version is also pinned only in `mise.toml`; there is no `rust-toolchain.toml` (the same information is not kept in two places). Only if an editor does not pick up the mise environment, add a `rust-toolchain.toml` with the same version.

```toml
[tools]
jj = "0.46.0"
jjui = "0.10.11"
rust = { version = "1.99.0", components = "rustfmt,clippy", targets = "wasm32-unknown-unknown" }
node = "24.14.1"       # LTS
pnpm = "10.25.0"
ripgrep = "15.1.0"     # used by check:english (6.4)
cargo-deny = "0.20.2"  # used by check:deps (6.6)
"github:EmbarkStudios/cargo-about" = "0.9.2"   # third-party notices (6.6)
"github:wasm-bindgen/wasm-bindgen" = "0.2.129"   # same version as the crate in Cargo.toml
"aqua:WebAssembly/binaryen" = "133"              # wasm-opt
```

### 3.2 Tasks (mise run)

Run with `mise run <task>`. A task always uses the tool versions pinned in 3.1. So tasks run with the same versions locally and in CI.

| Task | Description |
|---|---|
| `mise run check` | Must pass before opening a PR. Rust format check, clippy, tests; language conformance tests; English-only check (6.4); license check of dependencies (6.6); production web build, wasm smoke test, web type check, lint, unit tests |
| `mise run fix` | Runs `jj fix` with `tools/jj-repo-config.toml` to format every change in the stack (4.1) |
| `mise run wasm` | Builds the compute, render and language service modules in `web/wasm/` |
| `mise run check:web` | Builds the production app, loads all three wasm modules, checks types and formatting, runs lint and tests |
| `mise run conformance` | Runs the same language fixtures with the native CLI and a wasm test module |
| `mise run dev` | Builds all three wasm modules and starts the web app locally |
| `mise run install:web` | Installs the npm packages from `pnpm-lock.yaml`. `check:lang`, `check:web`, `check:deps`, and `dev` run it first |
| `mise run e2e` | End-to-end tests in browsers (Playwright) |
| `mise run figures` | Runs the [M2 comparison](../tests/figures/m2/README.md) with the release CLI. Included in `mise run check` |
| `mise run project` | Compares every file in the [sample project](project.md#verification) on native and wasm. Included in `mise run check:web` |
| `mise run push <BOOKMARK>` | Passes `check`, then pushes the bookmark with `jj git push -b BOOKMARK`. Replaces a pre-push hook. Name bookmarks as in 6.1 |

Example definitions:

```toml
[tasks.check]
description = "Checks to pass before opening a PR"
depends = ["check:rust", "check:lang", "check:english", "check:deps", "check:web", "figures"]   # dependencies run in parallel

[tasks."check:rust"]
run = [
  "cargo fmt --all --check",
  "bash tools/check-font-features.sh",
  "cargo clippy --workspace --all-targets --locked -- -D warnings",
  "cargo test --workspace --locked",
  "cargo check -p 'figlab-wasm*' --target wasm32-unknown-unknown --locked",   # every boundary package (Section 2)
]

[tasks."check:english"]
description = "Fail if CJK text appears outside test fixtures"
run = "rg -n --hidden --glob '!.git/' --glob '!.jj/' '[\\p{Han}\\p{Hiragana}\\p{Katakana}\\p{Hangul}]' --glob '!tests/import/**' --glob '!tests/**/fixtures/**' . && exit 1 || test $? -eq 1"   # rg exits 0 on a match, 1 on no match, 2 on an error. Tasks run with errexit, so use && and ||. --hidden also checks tracked dot folders such as .claude/ and .github/

[tasks."check:deps"]
description = "Check the licenses and sources of dependencies (6.6)"
run = "cargo deny --locked check licenses bans sources"
```

**Building the browser modules.** After `mise install`, run `mise run check:web` from a clean checkout.
This installs the locked npm packages and runs `pnpm run build` to build the wasm modules and the Vite site in `web/dist/`.
The production check uses Vite's manifest to find all three loaders.
Node runs their default initializers and checks the asset URLs, package names and separate memories.
Vite keeps the loaders and both bridges as separate entries.
[The worker test](../tools/check-worker.mjs) loads the production bridge and starts the built compute worker on another Node thread.
It checks graph replies, recovery after an error, point transfers and direct reads of draw data without shared memory.
[The language test](../tools/check-language.mjs) runs both workers. It holds a fit reply while it requests completion.
It checks stale messages, cancellation, index replacement and Unicode positions.

`check:web` also runs [the language conformance suite](../tests/lang/README.md#running-the-same-cases-on-wasm).
The CLI and the wasm example check the same expected diagnostics, array and variable values, and output paths.
Only the test module uses the copy of the font embedded in wasm.
The generated files stay under the Cargo target directory.

The shared runner evaluates [expressions](../tests/lang/README.md#expressions)
on an explicit stack. A long chain of operators does not grow the Rust call stack.
It charges stored samples and live expression results against the 2 GB budget.
Shared arrays count once per name to leave room for later writes.
Looking up a name borrows its existing samples with no extra charge.
An exact point read copies one sample. A range needs space for the selected data.
The host formats each logged value as a stream, so printing a result needs no second array.
Only a completed statement can change the session. An error keeps earlier results.

`mise-tasks/wasm` builds the three `cdylib` packages for `wasm32-unknown-unknown`.
Render and the language service use the `wasm` profile with opt-level `"z"`, LTO, one codegen unit and abort on panic ([ADR 0013](adr/0013-wasm-size-and-startup.md)).
Compute uses `wasm-compute`, which inherits those settings and changes opt-level to 3 for the whole module ([ADR 0017](adr/0017-compute-wasm-optimization.md)).
The native CLI keeps release opt-level 3.
Keep the wasm-bindgen crate and CLI at the same version. When Dependabot updates the crate, update the CLI pin in `mise.toml` in the same PR.
The script runs `wasm-bindgen --target web` and then `wasm-opt -Oz` for each module.
It writes `compute.js`, `render.js` and `lang.js` next to their TypeScript declarations and wasm files.
While the dev server is running, repeat `mise run wasm` after Rust edits. Cargo tracks which inputs changed.

- Short tasks go in `[tasks]` in `mise.toml`; longer ones (such as `push`) go in `mise-tasks/` as scripts. A description and arguments written in the comments at the top of a script appear in the `mise tasks` list and in completion.
- `mise-tasks/push`:

```sh
#!/usr/bin/env bash
#MISE description="Run checks, then push a bookmark with jj"
#MISE depends=["check"]
#USAGE arg "<bookmark>" help="The bookmark to push, named as in docs/development.md 6.1"
set -euo pipefail
bookmark="${usage_bookmark:?usage: mise run push <bookmark>}"
jj git push -b "$bookmark"
```

## 4. Using jj

### 4.1 Initial setup

This folder is already a colocated jj + Git repository. Create an empty repository on GitHub (no README, license, or .gitignore, so the histories do not split). Then:

```sh
jj commit                              # describe the current change and start a new one on top
jj git remote add origin git@github.com:<owner>/figlab.git
jj bookmark create main -r @-          # make the described change main (first time only)
jj git push --bookmark main            # a new bookmark is tracked automatically
```

Example user configuration (`jj config edit --user`):

```toml
[user]
name = "…"     # also used in the copyright line of LICENSE-MIT (6.6)
email = "…"    # the GitHub noreply address keeps your email private

# Commit signing (shown as "Verified" on GitHub). Check the setting names for your jj version
[signing]
behavior = "drop"
backend = "ssh"
key = "~/.ssh/id_ed25519.pub"

[git]
sign-on-push = true    # sign only when pushing
```

If changes were made before `user.name` and `user.email` were set, their author is empty. Fix them with `jj metaedit --update-author -r 'mutable()'`.

Repository configuration. jj does not read configuration from the repository itself, so it is kept in `tools/jj-repo-config.toml`. `mise run fix` passes it to jj with `--config-file`. To use the aliases in your own commands, copy it with `jj config edit --repo`.

```toml
[revset-aliases]
"trunk()" = "main@origin"
"stack()" = "trunk()..@"              # the changes currently stacked

[aliases]
# Rebase all work in progress onto the latest main, dropping changes that have already been merged
sync = ["rebase", "-s", "roots(trunk()..mutable())", "-o", "trunk()", "--skip-emptied"]

[fix.tools.rustfmt]
command = ["rustfmt", "--emit", "stdout", "--edition", "2024"]
patterns = ["glob:'**/*.rs'"]

# Only web/ is formatted with Prettier, the same files that check:web checks.
# Prettier would also rewrite the tables and lists of the Markdown documents.
[fix.tools.prettier]
command = ["pnpm", "exec", "prettier", "--stdin-filepath=$path"]
patterns = ["glob:'web/**/*.ts'", "glob:'web/**/*.tsx'", "glob:'web/**/*.css'", "glob:'web/**/*.json'", "glob:'web/**/*.html'"]

# Once figlab fmt exists, also format command and user function files
# [fix.tools.figlab]
# command = ["figlab", "fmt", "--stdin-filepath=$path", "-"]
# patterns = ["glob:'**/*.figc'", "glob:'**/*.figf'"]
```

`jj fix` formats every change in the stack, not only the working copy. Formatting that was missed can be fixed in bulk later, so hooks are not needed.

### 4.2 Daily workflow

```sh
jj git fetch                      # fetch the latest from GitHub
jj sync                           # rebase work in progress onto the latest main (alias from 4.1)
jj new trunk() -m "feat(lang): parse for blocks"   # start a new change on top of main
#   … edit. jj records changes automatically, so there is no add or commit …
jj new -m "test(lang): tests for for blocks"       # stack the next change on top
jj split                          # split a change that mixes several things
jj absorb                         # move fixups into the changes they belong to
jj fix -s 'roots(stack())'        # format the whole stack
jj bookmark create feat/lang-parse-for-blocks -r @-   # name the branch for the PR (6.1)
mise run push feat/lang-parse-for-blocks              # check, then push
gh pr create --head feat/lang-parse-for-blocks --fill
```

- To undo a mistake, use `jj undo`. To go back further, inspect the operation log with `jj op log` and use `jj op restore`.
- jjui (TUI) makes reordering and editing stacked changes easy.

### 4.3 Stacked changes and PRs

- **One PR is one logical change.** Large work is split into small stacked changes with jj, and each becomes a PR.
- A stacked PR uses the bookmark of the change below it as its base. When the PR below is merged and its branch is deleted, GitHub retargets the PR above to main automatically.
- After the PR below is merged, rebase the rest with `jj git fetch && jj sync` and push them all again with `jj git push --tracked`. This is safe. jj only overwrites the remote if it is still in the state last fetched (like `--force-with-lease`).
- **Always do this before you merge the PR above.** A squash merge puts a new commit on main. The branch of the PR above still holds the original commits of the PR below. Until it is rebased and pushed, the PR shows those changes again or has conflicts.
- GitHub retargets the PR above only when the branch below is deleted. So keep "Automatically delete head branches" turned on (5.1).

### 4.4 Merging

- On GitHub, **Squash and merge is the only merge method**. One commit on main is one PR, which keeps the history and release notes readable.
- After a squash merge, the local change remains as a separate commit. `jj sync` removes it. Its content is already on main, so the rebased change is empty. `--skip-emptied` then drops it.

### 4.5 Parallel work and AI agents

- `jj workspace add ../figlab-ws-<task> -r 'trunk()'` adds another working copy of the same repository. When AI agents work on tasks, give each agent its own workspace.
- Changes in every workspace are visible from the main folder with `jj log` and can be reviewed with `jj diff -r <change>`. Remove a workspace with `jj workspace forget` when it is no longer needed.
- If an agent's changes go wrong, the state before its operations can be restored from `jj op log`.

### 4.6 Things to watch out for with jj

| Item | Notes |
|---|---|
| Git hooks | jj does not run them. Checks run with `mise run check` and in CI |
| Git LFS | jj does not support it. Large test data is not stored in the repository; it is generated by scripts in CI |
| Git commands | In a colocated repository, read-only commands such as `git log` work, but do not use `git commit` or `git rebase` (they get out of sync with jj). `gh` is fine |
| Version differences | Option names change between versions, so pin the version with mise (3.1) |

## 5. GitHub settings

### 5.1 Repository settings and rulesets

- Public repository. The default branch is `main`.
- Squash and merge is the only merge method. Branches are deleted automatically after merging.
- The default message for squash merging is "Pull request title and description". The PR title becomes the subject line on main, and the description becomes the body. This keeps the `Assisted-by:` line (6.1).
- Ruleset for main:
  - Changes must go through a PR
  - CI must pass. The required checks are the `rust`, `lang`, `deps`, and `web` jobs of `ci.yml`, and `title` of `pr-title.yml`
  - `english` runs on every PR but is not required. A non-English word does not break main, `mise run check` runs it before every push, and agents merge only when every check passes (AGENTS.md). So the owner can still merge a deliberate exception
  - Force pushes and deletion are blocked
  - Linear history is required
  - Approvals (reviews) are not required, since there is a single developer
- Ruleset for tags `v*`: deletion and updates are blocked.

### 5.2 Actions (CI)

Standard runners are free for public repositories. Every workflow sets up the tools in `mise.toml` with `jdx/mise-action`. It then runs tasks with `mise run …`. So CI uses the same tool versions and the same steps as local work.

| Workflow | Trigger | Content |
|---|---|---|
| `ci.yml` | PRs, pushes to main and manual runs | See the CI jobs below. Manual runs use macOS for the ARM64 comparison. |
| `pages.yml` | Pushes to main | Tests and publishes the web app and notices. Verifies the deployed files and SVG downloads. M4 adds the command reference |
| `release.yml` (M5) | Publishing a Release (tag `v*`) | Builds the `figlab` command for macOS (arm64, x86_64), Linux, and Windows. Attaches the binaries to the Release with artifact attestations (build provenance) |
| `bench.yml` | Pushes to main and manual runs | Measures Quick Plot import, navigation and series changes (spec.md Section 13). Publishes a job summary and keeps the individual measurements as JSON for 30 days |
| `fuzz.yml` | Weekly | Fuzzes the parser and CSV detection |
| `audit.yml` | Weekly, and PRs that change `Cargo.lock` | Checks Rust dependencies for known vulnerabilities (RustSec) with `cargo deny check advisories`. Dependabot covers npm (5.6). This is not a required check, so a new advisory does not block unrelated PRs |
| `pr-title.yml` | PRs | Checks that the PR title follows the conventions (6.1) |

CI jobs (`ci.yml`):

| Job | Content |
|---|---|
| rust | Format check, clippy (warnings are errors), Rust tests including `figlab test tests/lang`, and a wasm target check of all boundary packages |
| lang | Schema and consistency checks of `spec/*.json` and the expected results in `tests/lang` and `tests/import` (`tools/check-spec.mjs`). The web job also checks the marked language examples in `docs/language.md` and `docs/spec.md` on native and wasm |
| english | Fails if CJK text appears outside test fixtures (6.4) |
| deps | `mise run check:deps`: the licenses of Rust and npm dependencies are on the allow list, and crates come only from crates.io (6.6) |
| determinism | Compares SHA-256 hashes of selected xy pairs and SVG bytes across Linux x86_64, ARM64 and wasm on Node for both M2 inputs. Extend to the conformance cases as the runner grows (spec.md Section 13) |
| numeric | Comparison with the certified values of NIST StRD |
| web | Production build, wasm smoke test, language conformance on native and wasm, type check, lint, format check and unit tests. Compare [the command inventory and project replay](replay.md#release-checks) with the CLI. In M5 the job also uses Vite's manifest to find the hashed assets in the Pages build. It compares the gzip -9 sizes with the budgets in ADR 0013 for each startup module, the startup JS, the startup fonts, the whole startup download and each export module |
| e2e | Playwright. All features in Chromium; Quick Plot and export in Firefox and WebKit. Includes graph interactions (zoom, tooltips, showing/hiding series from the legend, the view-state export dialog) |
| figures | Runs the [M2 figure comparison](../tests/figures/m2/README.md) on Linux ARM64 for PRs and pushes to main. Manual runs use macOS ARM64 in a separate concurrency group. The web job runs the comparison on Linux x86_64 and wasm. It compares Chrome and Firefox downloads to the Linux CLI. Both jobs keep actual files and any SVG diffs for seven days. M5 adds the five publication figures and image diffs |

- Actions are pinned by commit hash, not by version tag. A tag can be moved to other code, but a hash cannot.
- Each job installs only the tools it needs (`install_args` of `jdx/mise-action`) and runs its task with `mise run --skip-tools`, so it does not install the other tools.

### 5.3 Pages

- After [Pages setup](pages.md), each merge to main publishes the web app at `https://<owner>.github.io/figlab/`. The app uses relative paths. The Service Worker comes in M5.
- The same site hosts `reference.html`. It lists commands, functions and fit models from `spec/commands.json`. Quick Plot loads the same search and topic components when **Help** opens. Only the public page changes the URL when a user chooses a topic.
- The site has a page with the third-party license notices (6.6). The About dialog in the app links to it.
- Pages cannot host per-PR previews. If needed, keep the build output as an artifact or consider another host [To confirm].

### 5.4 Releases

- Versions follow Semantic Versioning (0.x for now). The storage format version (`manifest.json`) is managed separately from the app version.
- Set the same version in `package.json` and `[workspace.package]` in `Cargo.toml`. Update `Cargo.lock`. Check the version in About and with `figlab --version`.
- M3 releases Quick Plot on Pages (5.3). After CI and Pages pass, set `sha` to the tested commit on main. Run `gh release create v0.1.0 --target "$sha" --generate-notes` to tag that commit and publish the release.
- For v0.2, run the [M4 release checks](replay.md#release-checks). Record the results in [#119](https://github.com/maisal/figlab/issues/119). Use the verified commit on main for the release.
- Release notes are generated automatically, grouped by label (5.5) (`.github/release.yml`).
- Starting in M5, `release.yml` attaches CLI binaries to each release. Each binary archive contains `LICENSE-MIT`, `LICENSE-APACHE`, and `THIRD-PARTY-NOTICES.html` (6.6).

### 5.5 Issues, Projects, milestones, labels

- **Milestones**: match the releases in roadmap.md (v0.1, v0.2, and v0.3, which completes the MVP), then v1.
- **Projects**: a single board tracks Issues and PRs as "To do / In progress / In review / Done".
- **Labels**:
  - Area: `area:lang`, `area:core`, `area:io`, `area:render`, `area:web`, `area:fit`, `area:docs`, `area:ci`
  - Kind: `kind:bug`, `kind:feature`, `kind:spec` (specification changes), `kind:chore`
- **Issue templates** (Issue forms):
  - Bug: figlab version, browser, OS, commands that reproduce the problem (part of `history.figc`), files that reproduce it (only if they may be published). That commands serve directly as reproduction steps is an advantage of figlab's design
  - Feature request
  - Specification change proposal: the document and section to change, the reason, the impact
- **Discussions**: enabled for usage questions (optional).
- Open questions in the documents are tracked as Issues labeled `kind:spec`. The documents refer to them by Issue number, and an Issue is closed by the PR that updates the specification.

### 5.6 Security

- Dependabot: opens PRs for updates and security fixes of cargo, npm, and GitHub Actions dependencies.
- Code scanning (CodeQL): for JavaScript/TypeScript. Check the status of Rust support when setting it up.
- Secret scanning and push protection: enabled by default for public repositories.
- `SECURITY.md`: how to report vulnerabilities (enable Private vulnerability reporting).

### 5.7 Templates

- `.github/PULL_REQUEST_TEMPLATE.md`:
  - Related Issue
  - Whether the specification (spec.md, language.md, `spec/*.json`) changes, and if so, whether it changed in the same PR
  - Whether tests were added (including conformance tests and figure comparisons)
  - Whether `mise run check` passed
  - Screenshots if the UI changes

## 6. Conventions

### 6.1 Commit messages, PR titles, and branch names

Use Conventional Commits. PRs are squash-merged, so the PR title becomes the subject line of the commit on main (5.1).

```
<type>(<area>): <summary>

feat(lang): add for blocks
fix(io): detect Shift_JIS files without BOM
docs(spec): describe category axes
```

- Types: `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`, `ci`, `chore`
- Areas: the same as the area labels (5.5)
- Written in English (6.4)
- Changes made with AI help end with an `Assisted-by:` line that names the tool (for example `Assisted-by: Claude Code`). PR descriptions end with the same line, so it stays on main after a squash merge. The rule is in AGENTS.md.
- Claude Code's own attribution and built-in git instructions are turned off in `.claude/settings.json` (`attribution.commit` and `attribution.pr` are empty, `includeGitInstructions` is `false`). This avoids two different attribution rules, and avoids git-based commit steps that conflict with jj. The file is committed, so it also applies to Claude Code sessions in the cloud.

Branch names:

One PR is one jj change (4.3). So each PR has its own branch, named after that change. In jj, the branch is a bookmark.

```
<type>/<area>-<summary>

feat/lang-for-blocks
fix/io-shift-jis-without-bom
docs/spec-category-axes
```

- `<type>` and `<area>` are the same as in the PR title. If the title has no area, the name is `<type>/<summary>`.
- `<summary>` is 2–5 words from the summary in the PR title. Leave out words that add nothing, such as "add", and words that repeat the area.
- Use only lowercase ASCII letters, digits, and `-` after the `/`. Keep the whole name under 50 characters.
- Create the bookmark yourself with `jj bookmark create <name> -r <change>`. Do not use `jj git push -c`. It makes names like `push-xxxx` that say nothing about the change.
- Keep the name while the PR is open. GitHub cannot change the branch of an open PR. Do not reuse a name after its PR is merged or closed.

### 6.2 Updating documents and tests

- A PR that changes behavior also changes the relevant documents (spec.md, language.md, `spec/*.json`) and tests in the same PR.
- Code examples in the documents are checked in CI (5.2), so CI fails if the documents and the implementation differ.

### 6.3 Architecture decision records (ADR)

Significant decisions are recorded one per file in `docs/adr/` (context, options, decision, rationale). Since the repository is public, anyone can later see why things are the way they are. The rules and a template are in `docs/adr/README.md`. The first records, from the decisions made so far:

| Number | Decision |
|---|---|
| 0001 | Computation uses a custom command language and Rust/wasm, not Python |
| 0002 | The command language has a strict syntax: each statement can be read in only one way (language.md) |
| 0003 | The storage format is a folder of JSON and .npy files, with zip to bundle it into one file |
| 0004 | The only loop is `for` over a collection of known size |
| 0005 | The name is figlab |
| 0006 | The UI language is English only |
| 0007 | Rendering and export are done in Rust (spec.md 9.1) |
| 0008 | Everything in the repository is written in plain English (6.4, 6.5) |
| 0009 | The license is MIT OR Apache-2.0 (6.6) |

### 6.4 Language of the repository

Everything in the repository is written in English:

- Documents (docs/, README, AGENTS.md, ADRs, `tests/**/README.md`)
- Code comments, rustdoc, and docstrings (TSDoc/JSDoc)
- Identifiers, test names, log messages, and user-facing strings (the UI language is English as well, spec.md Section 13)
- The descriptions in `spec/*.json` (shown as help in the app)
- Commit messages, PR titles and descriptions, Issues, review comments, and release notes

Exceptions:

- Test fixtures that must contain non-English text. Examples: Japanese files in Shift_JIS or UTF-8 for import tests (`tests/import/`), and labels with CJK characters for text rendering tests (`tests/**/fixtures/`). Explain each fixture in English in the README of its folder
- Files under `local/`, which is ignored by `.gitignore` and never committed (personal notes, etc.)

Check: `mise run check:english` (also run in CI) fails if tracked files outside the fixture folders contain CJK characters (Han, Hiragana, Katakana, Hangul). Symbols such as `√`, `χ²`, `Å`, `×`, and `…` are allowed.

### 6.5 Writing style

Write plain English: short sentences, few linking words, and common words. Technical terms are fine. This does not need to be strict. The rules are in AGENTS.md.

### 6.6 License

figlab is dual-licensed under MIT OR Apache-2.0, like most Rust projects. Users may choose either license.

- The license texts are `LICENSE-MIT` and `LICENSE-APACHE` at the root. `LICENSE-APACHE` has the official terms, unchanged. It leaves out the appendix on how to apply the license, as the Rust project does.
- The copyright line in `LICENSE-MIT` names the maintainer and "figlab contributors". The maintainer name is the same as `user.name` in jj (4.1). Contributors keep the copyright to their own work.
- `Cargo.toml` sets `license = "MIT OR Apache-2.0"` once in `[workspace.package]`, and each crate uses `license.workspace = true`. `package.json` has `"license": "MIT OR Apache-2.0"`.
- Source files do not need license headers.
- The README ends with a License section that links to both files, followed by this contribution text (the usual text in Rust projects):

  > Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

  No CLA and no DCO sign-off are required.

Dependencies and bundled files:

- Allowed licenses: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, and OFL-1.1 (fonts only). Public domain data is also fine (e.g. NIST StRD in `tests/numeric`).
- The Minpack license (SPDX `Minpack`) is allowed only for code ported from MINPACK and copied into figlab, such as the fitting code (ADR 0015). The full Minpack notice is kept next to the copied code and in the third-party notices.
- GPL, LGPL, AGPL, and other copyleft licenses are not allowed. Adding another license to the list needs a reason, written as a comment in `deny.toml`.
- Rust: `deny.toml` holds the allow list. `cargo deny check licenses bans sources` runs in `mise run check` and in CI (5.2).
- npm: `tools/check-npm-licenses.mjs` checks `pnpm licenses list --json` in `check:deps`. Packages that ship in the app (`dependencies`) must use a license on the list. Packages used only to build and test (`devDependencies`) never ship, so a few more licenses are allowed for them. The script lists them, each with a reason (for example MPL-2.0, used by a build tool).
- Bundled fonts (spec.md 9.2) are shipped with their own license files. [Font preparation](fonts.md) gives the source and checksums for Arimo Regular.
- Code copied from other projects must use an allowed license. A comment at the copied code names the source and the license.

Third-party notices:

- To build the notices alone, run `mise run install:web` and then `mise run notices`. [The generator](../tools/notices.mjs) writes `THIRD-PARTY-NOTICES.html` for the web app. It combines the Rust license report from `cargo about generate` (settings in `about.toml`) with the license files of production npm packages and the bundled font. See [Pages](pages.md#third-party-notices).
- Pages publishes this file with the app (5.3). Each CLI binary archive includes it (5.4).

## 7. Test layout

| Kind | Location | What it checks | How to run |
|---|---|---|---|
| Unit tests | Each crate, web/src | Single functions and components | `mise run check`, CI |
| Language conformance tests | tests/lang | Grammar, semantics, error codes (language.md 10.4) | `mise run conformance` for [parsing and M2 execution](../tests/lang/README.md) |
| Numerical verification | tests/numeric | Correctness of built-in functions and fitting | CI |
| Import tests | tests/import | Automatic CSV detection (spec.md 10.1) | CI |
| Figure comparison | tests/figures | The acceptance figures have not changed | `mise run figures`, CI |
| Determinism tests | (uses the results above) | Bit-identical results across CPU architectures and wasm. Manual runs also compare operating systems. | CI |
| End-to-end tests | web/e2e | The flow from dropping a file to exporting, differences between browsers | `mise run e2e`, CI |
| Fuzzing | fuzz/ | No crashes on malformed input | Weekly CI |
| Performance | Benchmarks in crates, web | Targets in spec.md Section 13 | Pushes to main |

- Expected figures are primarily SVG, so diffs are readable. PNGs are few and small (Git LFS is not used).
- Instrument files used in import tests are limited to files that may be published (self-made, or redistributable), with their sources and licenses listed in `tests/import/README.md`.

## 8. Working with AI agents

- **AGENTS.md** (`CLAUDE.md` only imports it) is the single place for these rules. It states:
  - Which documents to follow: `spec/*.json` and language.md are the formal definition of the language. spec.md is the specification. draft.md holds the requirements
  - The documents to read before starting work, and the commands to use (`mise run check`, `figlab check`)
  - History is manipulated with jj only; never use `git commit` and similar commands
  - One task is one jj change (stacked if needed), described as in 6.1
  - Changes and PR descriptions made with AI help end with an `Assisted-by:` line that names the tool
  - When behavior changes, the documents and tests are updated in the same change
  - Everything written to the repository is in plain English (6.4, 6.5), even when instructions are given in another language. It also lists the writing style rules
  - Which subagent to use for each kind of task, and how changes are reviewed (a Reviewer and a Critic)
- **Subagents**: the Claude Code subagents are defined in `.claude/agents/`. Each file sets its model and effort. The files are committed, so every session uses the same agents.
- **Workspaces**: each agent gets its own working copy with `jj workspace add` (4.5).
- **Agents on GitHub**: the Claude Code GitHub Action can start work from Issues or PRs. If it is used, only repository maintainers can start it, because anyone can comment on a public repository. The API key is kept in Actions secrets [To confirm].
- **Language verification**: commands and examples written by AI are checked with `figlab check` and the conformance tests. This is where the strict definition of the language pays off.

## 9. Specification changes found while designing this process

While designing this process, some places were found where spec.md did not fit. Both changes below have been applied.

- **Move rendering and export to Rust.** spec.md Section 4 originally placed layout, draw data, and export on the main thread in TypeScript. That would make it impossible for `figlab run` to export figures, or to verify that the browser and the command line produce the same figures. The change:
  - Layout, text measurement, draw data, and SVG/PDF/PNG export are written in Rust and run as wasm in the browser
  - ADR 0013 split them into crates and wasm modules: `figlab-render` makes the layout and the draw data and writes SVG. PDF and PNG export live in `figlab-export-pdf` and `figlab-export-png`, and their wasm modules load the first time the user exports (Section 2)
  - Screen display (Canvas/WebGL) is drawn by TypeScript from the same draw data
  - Candidate Rust libraries (all pure Rust, and all work in wasm):
    - text shaping: rustybuzz (a Rust port of HarfBuzz)
    - font loading and subsetting: ttf-parser, subsetter
    - PDF export: krilla or pdf-writer
    - PNG export: tiny-skia
  - ADR 0010 chose harfrust with skrifa for text shaping and fonts, and pdf-writer with subsetter for PDF
  - Making PNGs with tiny-skia instead of Canvas gives the same images in the browser and on the command line
- **Location of documents**: the documents are in `docs/`. `commands.json` and `errors.json` are in `spec/`, with their JSON Schemas in `spec/schema/`.

## 10. First steps

1. Create the public repository `figlab` on GitHub and push the first commit (4.1). It has the documents in `docs/`, README, the license files, SECURITY.md, AGENTS.md, CLAUDE.md, and `mise.toml`.
2. Set the merge settings and the ruleset for main (5.1). Required CI checks are added in step 4. Then add ADRs 0001–0009 as the first PR.
3. Add the remaining tasks to `mise.toml`, the Cargo workspace with empty crates, and the `web/` skeleton.
4. Set up `ci.yml` (at first only the rust, english, and web jobs), and make its jobs required checks. Also set up Dependabot, PR and Issue templates, labels, and milestones.
5. Write `spec/commands.json`, its schema, and the first conformance tests in `tests/lang`. Then start implementing `figlab-lang`.
6. Build a minimal `figlab-render` (xy lines and markers, axes, SVG) and add the first figure comparison test in `tests/figures`.
7. Publish the web app with `pages.yml`.

The work after these steps is planned in roadmap.md.

## 11. Open questions

| # | Question | Current answer |
|---|---|---|
| 1 | Repository owner (personal account or organization) | Personal account |
| 2 | Commit signing | SSH key, signing on push |
| 3 | Per-PR preview deployments | Not for now |
| 4 | Whether to run AI agents on GitHub | If so, only maintainers can start them |
| 6 | Moving rendering and export to Rust (Section 9) | Yes (applied to spec.md) |
