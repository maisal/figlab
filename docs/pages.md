# Publish Quick Plot on GitHub Pages

The [Pages workflow](../.github/workflows/pages.yml) publishes the web app at
[maisal.github.io/figlab/](https://maisal.github.io/figlab/).
It runs on pushes to `main` in `maisal/figlab`. Pull requests have no deployment.

Choose **Help** in the Quick Plot header to browse topics without leaving the plot.
Press Enter to open a match. In the search box, Escape clears a search.
With the box empty, Escape closes the panel.

Open [Reference](https://maisal.github.io/figlab/reference.html) from the same header to view a separate page.
Each topic has a direct link, such as [gauss](https://maisal.github.io/figlab/reference.html#gauss).
The panel and page share the same search and topic details from
[commands.json](../spec/commands.json). Search by name, description or option.
The public page lists only built-ins, including features still in development.

## Enable Pages once

The repository owner opens [Settings → Pages](https://github.com/maisal/figlab/settings/pages).
Under **Build and deployment**, set **Source** to **GitHub Actions**.
Skip the suggested templates. This repository supplies its own workflow.
Restrict the `github-pages` environment to deployments from `main`.
See [GitHub's publishing source guide](https://docs.github.com/en/pages/getting-started-with-github-pages/configuring-a-publishing-source-for-your-github-pages-site#publishing-with-a-custom-github-actions-workflow).

The next merge starts a [Pages run](https://github.com/maisal/figlab/actions/workflows/pages.yml).
If a deploy failed while Pages was disabled, rerun the whole workflow for
the current tip of `main`. This rebuilds the artifact even if it has expired.

## What the workflow checks

1. **Build** runs `mise run check:web` with the same pinned tools as CI.
   It tests the production build in Chrome before uploading `web/dist/`.
   Vite uses relative paths, so the app loads from the project directory.
   [The asset check](../tools/check-pages.mjs) finds the compute worker and
   both wasm files in Vite's manifest. It records the full commit SHA and
   the SHA-256 of each public file in [revision.json](https://maisal.github.io/figlab/revision.json).
   The build also logs the SHA-256 of this record.
2. **Deploy** publishes that artifact. Only this job has permission to deploy.
   It runs without checking out the repository. Before every deployment, it
   checks that the revision still matches the tip of `main`. If a newer merge
   has superseded the build, follow the Pages run for that merge instead.
3. **Verify** checks the live record against the build's digest and commit.
   It fetches the page and every recorded file under `/figlab/`, including
   the notices page, Arimo Regular and its license. Redirects, missing files,
   unexpected hashes and incorrect wasm content types fail the check.
   The job makes up to 12 attempts to allow time for the site to update.
4. The same job builds the CLI at that commit and runs the
   [M2 example](../tests/lang/m2/README.md). The [browser test](../web/e2e/plot.mjs)
   drops the CSV on the live page in Chrome and Firefox. In each browser,
   it checks the canvas and saves
   `fig1.svg`. It resizes the window and downloads again. Both downloads
   must match each other and the CLI output byte for byte. The test also
   checks import settings, navigation, bar charts and Quick Fit.

The verification job has read access only. A failed check after deployment
leaves the published site in place. Inspect the failed step before retrying.

## Third-party notices

Open **About** in Quick Plot and choose **Third-party notices**.
The link opens `THIRD-PARTY-NOTICES.html` in a new tab under the app's base URL.
The dev server and production build both run `mise run notices` before Vite.
The generated page in `web/public/` stays out of version control.

[The generator](../tools/notices.mjs) uses the pinned `cargo-about` and
[`about.toml`](../about.toml) for the Rust packages targeting WebAssembly.
It fetches the locked packages before reading their licenses offline.
For libm and ryu it uses the original files when the report supplies a template.
The [fitting solver](../crates/figlab-core/src/fit/lm) is part of figlab-core.
The generator reads its MIT and Minpack notices directly from that folder.
This product includes software developed by the University of Chicago, as Operator of Argonne National Laboratory.
The page also includes the licenses of direct and transitive production packages
from `pnpm licenses list --prod` and the [Arimo license](../web/public/fonts/OFL.txt).

`mise run check:web` checks the notices in `web/dist/` and tests the asset
list against the Vite manifest. The Pages build omits hidden files and
directories from that list. It fails if a required entry or file is missing.

## Repeat the live comparison

Use a clean workspace at the commit shown in the Pages run. From its root,
with Chrome installed, copy the full commit SHA and the `revision.json SHA-256`
from the build log into the first two lines below. A newer deployment changes
the expected values.

```sh
export GITHUB_SHA='<40-character commit SHA>'
export PAGES_DIGEST='<64-character revision.json SHA-256>'
export FIGLAB_URL='https://maisal.github.io/figlab/'
mise run install:web
mise exec node -- node tools/check-pages.mjs verify

project=$(mktemp -d)
mkdir "$project/raw"
cp tests/import/utf8_bom.csv "$project/raw/"
mise exec rust -- cargo run --locked -p figlab-cli -- run tests/lang/m2/figure.figc --project "$project"
BROWSER_CHANNEL=chrome FIGLAB_REFERENCE="$project/fig1.svg" FIGLAB_OUTPUT="$project/browser.svg" \
  mise exec node -- node web/e2e/plot.mjs
cmp "$project/fig1.svg" "$project/browser.svg"
```

For a visual check, open the deployment in a fresh browser window with the
Network panel open. Drop [the shared CSV](../tests/import/utf8_bom.csv).
Confirm the line, ticks and axis titles `time` and `signal`.
Check the worker script, compute and render wasm requests, and
`fonts/Arimo-Regular.ttf` against the paths in `revision.json`.
The hash in each generated file name can change from one build to the next.

## Record M2 acceptance

After the live checks pass, record the site URL, full commit SHA, browser and
version, links to the CI and Pages runs, and the two SVG comparisons in
[#41](https://github.com/maisal/figlab/issues/41). The Pages run summary
includes the CLI output hash. Include the result of the visual check.
Keep M2 open until the published site passes.
