# figlab Specification (draft)

- Based on: draft.md (2026-10-09 version, after Decision 1 was changed)
- Related documents: language.md (formal definition of the command language)
- Status: Draft. Where a requirement is still `TBD` in the draft, this document makes a proposal, marked **[Proposal]**. Points that need the owner's confirmation are marked **[To confirm]**. Open questions are collected in Section 15.

## 1. Overview

figlab is a browser application (SPA) for making publication figures. Data is kept in folders that can be nested. Calculations and fits are done with a readable command language. Graphs have sizes in physical units and are exported as SVG, PDF, or PNG. There is no server. Everything runs in the browser.

### 1.1 Goals

figlab focuses on the following two use cases and aims to be easier to use for plotting than spreadsheet software (Excel, Google Sheets, etc.).

1. **Checking measurement data (Quick Plot).** Drop a CSV or similar file, plot it immediately, and check it while switching columns.
2. **Publication figures.** Refine the graph checked in Quick Plot as is, and export it as a figure ready for publication.

Data entry, data editing, and general-purpose calculation are left to spreadsheet software and are out of scope for figlab. The table view is limited to inspection and light edits.

Common problems when plotting in spreadsheet software, and how figlab addresses them:

| Common problem in spreadsheet software | figlab |
|---|---|
| In line charts, the x axis is treated as categories rather than numbers, and the spacing is wrong | Numeric columns are always drawn on numeric axes. A category axis is used only when a string column is given (8.3.1) |
| The x column has to be fixed every time | The first numeric column becomes x automatically. Other columns are switched with a click (1.2) |
| Setting color and marker for each series takes many clicks | Graphs are drawn from the start in a default style suited to publications. Templates change many settings at once (8.7) |
| Log axes, exponent notation, and super/subscripts in labels are tedious | Log axes are toggled with a single key. Labels are written as `\it{E}` or `x^{2}` (8.4) |
| Hard to make figure sizes consistent in mm | The plot area size is set in mm (8.1) |
| Row limits, and large data is slow | 10 million points are drawn with decimation (9.3) |
| Checking the value of a point is tedious | Hovering shows the original data value with units (12.3.2) |
| Overlaid series are hard to read, and hiding one temporarily is tedious | Click a legend entry to hide a series temporarily; double-click to show only that series (12.3.3) |
| Fitting is limited to a few trendline types | Gaussian, Lorentzian, Voigt, etc. with parameter errors. In Quick Plot, a fit needs only a selected range (6.5.1) |
| Nothing records what was done, so the same figure cannot be recreated | Every operation is recorded as a command in the history and can be re-run (6.6) |
| PDF exports look different depending on the environment | Exports are made from the same draw data as the screen, with fonts embedded (Section 9) |

### 1.2 From Quick Plot to a publication figure

1. **Drop a file and it is plotted.** Import settings are detected automatically (Section 10) and the data is plotted immediately, without a confirmation dialog. The preview opens only when the detection needs correcting.
2. **Choose different columns.** In the Quick Plot panel (12.2), selecting the x column and checking y columns re-plots the data.
3. **Inspect.** Drag to zoom and double-click to reset. Hover over a point to read its value. Click a legend entry to hide a series for a while. Press a key to switch an axis to log scale (12.3).
4. **Fit right away.** Select a range and a model to run a fit. The curve and the parameters (value ± error, with units) appear on the graph (Quick Fit, 6.5.1).
5. **Prepare the figure.** Apply a template to the same graph, set its size in mm, and export it. Fit curves are carried over. There is no need to start over.

- **Quick Plot works without creating a project.** It needs no folder access permission, so it also works in Safari and Firefox. When the user wants to keep the work, they save it as a project at that point (saving requires Chrome / Edge).
- Operations in Quick Plot are also recorded as commands, and they become part of the history when the work is saved as a project.
- **Steps 1–5 need no commands. They can all be done in the GUI.** Inside, each GUI operation runs as a command.

## 2. Design principles

The draft's "convenience over a rich feature set" is made concrete as follows.

- **Ready immediately.** The page is usable within 2 seconds of opening. No large runtime is loaded. Dropping a file plots it with no setup.
- **Readable at a glance.** Commands are written with English words and `key=value`, as in `plot fig1 norm vs energy style=markers`.
- **Most things can be done in the GUI.** Every GUI operation is recorded in the history as the matching command. Users who do not remember a command can learn it from the history.
- **Publication-ready defaults.** Good defaults matter more than more features. With no settings, a figure should already be ready for a paper (fonts, line widths, tick directions).
- **Strict and verifiable.** The command language is defined by an unambiguous grammar and has no implicit behavior. People and AI can check syntax, run commands, and compare results without a browser (6.7).

## 3. Premises and their consequences

| Decision (draft) | Content | Consequence in this document |
|---|---|---|
| 1. Language | A command language with its own syntax (computational core in Rust/wasm) | The command language (Section 6, language.md). The computational core (array storage, arithmetic, fitting, decimation, import) is written in Rust, compiled to WebAssembly, and runs in a Web Worker (Section 4) |
| 2. Evaluation timing | Compute once | No dependency tracking. The value at the time of assignment is stored |
| 3. Browsers | Saving limited to Chrome | Project folders are read and written directly with the File System Access API. Saving is supported in Chrome / Edge (Chromium-based). Quick Plot (1.2), which needs no project, also works in Safari / Firefox |
| 4. Storage format | Something like the Excel file format | The contents are JSON and data files in standard formats. A folder is used while working; a zip file is used to bundle everything into one file (Section 11) [To confirm] |
| 5. Data size | 10 million points per series, 10 GB per project | Not all data is kept in memory (it is loaded when used). Drawing uses decimation and Canvas/WebGL (Section 9) |
| 6. Output | SVG / PDF / PNG | Screen display and exports are made from the same drawing model (Section 9) |

About Decision 5: WebAssembly (32-bit) can use at most 4 GB of memory, and less in practice. A 10 GB project cannot be held in memory at once, so arrays are loaded when used and unloaded when not in use. 10 million float64 values take 80 MB per array, which is fine one array at a time.

## 4. Architecture

```mermaid
flowchart LR
  subgraph Main["Main thread"]
    UI["UI (TypeScript)<br/>data browser, tables, graphs, command line"]
    Model["Graph model (JSON)"]
    View["View state<br/>(zoom range, temporary scales and hidden series)"]
    subgraph Render["Render module (Rust → wasm)"]
      Ops["Graph operations<br/>(check, apply, inverse)"]
      Layout["Layout<br/>(pt units, text placement)"]
      Scene["Draw data<br/>(list of lines, text, etc. and hit-test data)"]
      SVG["SVG export"]
    end
    Screen["Screen drawing (TypeScript)<br/>Canvas / WebGL, overlay, tooltips"]
    FileIO["File I/O<br/>(File System Access API)"]
    UI --> Ops --> Model --> Layout
    View --> Layout
    Layout --> Scene
    Scene --> Screen
    Scene --> SVG
    Screen -- "mouse and key input" --> UI
  end
  subgraph Export["Export modules (Rust → wasm)<br/>loaded on first export"]
    PDF["PDF export"]
    PNG["PNG export"]
  end
  subgraph Worker["Compute worker (Rust → wasm)"]
    Interp["Command language checking and execution"]
    Store["Array store"]
    Num["Numerics<br/>fitting, decimation, nearest-point search, etc."]
    Parse["Import<br/>CSV, Parquet, .npy"]
    Interp --> Store
    Interp --> Num
    Parse --> Store
  end
  subgraph LS["Language service worker (Rust → wasm)"]
    Lang["Parsing and checking<br/>completion, help, formatting"]
    Index["Name index<br/>(arrays, folders, functions)"]
    Lang --> Index
  end
  UI <-- "commands, data requests, change notifications" --> Interp
  Interp -- "graph operations" --> Ops
  Num -- "decimated points, nearest points" --> Layout
  FileIO -- "File objects, file handles<br/>(the worker reads and writes the contents)" --> Store
  UI <-- "text being typed, completions, errors" --> Lang
  Store -- "changes to names, types, shapes" --> Index
  Scene -- "a copy of the draw data<br/>and the font bytes" --> PDF
  Scene -- "a copy of the draw data<br/>and the font bytes" --> PNG
```

- **The compute worker is the single owner of the data** (in Rust memory). The UI requests only what it needs for display (the visible rows of a table, points decimated to the drawing resolution for a graph).
- **Data moves between threads only by `postMessage`, with every ArrayBuffer in the transfer list** (ADR 0012). The page is not cross-origin isolated (Section 13, Distribution), so no memory is shared. Data is copied once at each wasm boundary: out of the wasm memory of the sender, and into the wasm memory of the receiver if it uses the data in wasm. Big arrays stay in the compute worker. Data crosses only when the main thread needs it:
  - display data for most views: decimated points, visible table rows, nearest points, and fit results
  - the whole trace for WebGL markers (9.3) and for export of marker traces
- **The graph model on the main thread (JSON) is the single owner of each graph.** GUI operations and commands both change a graph through the same "graph operations". A graph operation has a fixed kind and typed arguments. This gives three benefits:
  - GUI operations can be recorded in the history as matching commands
  - Undo/Redo can be built from inverse operations
  - Graphs can be edited while calculations run
- **Graph operations are applied by Rust code on the main thread** (ADR 0016).
  - The crate `figlab-graph` defines the graph model, the graph operations, their checks, and their inverses. The render module links it, and `figlab run` links the same crate, so the browser and the command line change graphs the same way
  - The compute worker does not keep graphs. A graph command (such as `plot` or `style`) becomes a graph operation, which the worker sends to the main thread. The worker waits for the result before it runs the next statement, so an error (for example an unknown trace, E3001) belongs to the command that caused it
  - A GUI operation is applied at once on the main thread. The compute worker then formats it as a command and records it in the history (6.6)
- Operations that change data (import, calculation, table edits) are all executed as commands in the compute worker. When done from the GUI, the generated command is recorded in the history.
- **Drawing is split between the Rust render module and TypeScript** (9.1).
  - The Rust render module (wasm) decides what to draw and where: layout, text placement, and building the draw data. It also writes SVG
  - PDF and PNG are written by two more Rust wasm modules, export-pdf and export-png. They load the first time the user exports, and they take a copy of the draw data and the font bytes (ADR 0013)
  - The command-line tool `figlab run` uses the same Rust code for rendering and export, so the browser and the command line produce the same figures
  - TypeScript draws the draw data on Canvas / WebGL. It also handles mouse and key input, the overlay (cursor, selection, highlights), and tooltips (12.3)
  - The render module runs on the main thread, not in the compute worker. Laying out a single graph is cheap, so the screen stays responsive while fits or imports are running
- **The computational core is a Rust library.** It is built for the browser (wasm) and for the command line (native). Both give bit-identical results (language.md 10.2).
- **The language service runs in its own worker, separate from the compute worker.** It uses the same Rust code as `figlab check`. It provides highlighting, completion, help, error reporting, and formatting (12.1). It does not hold array contents. It only gets an index from the compute worker: names, types, shapes, and whether coordinates are set. So completion keeps working during long fits or `for` loops.
- **Every statement finishes.** The only loop is `for` over a collection of known size, and there is no recursion. Fitting has an iteration limit.
- **A `for` loop can be stopped between iterations.** The compute worker runs `for` one iteration at a time. Between iterations, it checks for stop requests. A single statement is never stopped halfway. If the compute worker stops responding, a new worker is started. The state is then restored from the last save (from v1, from the crash-recovery snapshot).

### 4.1 Technology

| Part | Choice |
|---|---|
| UI and screen drawing | TypeScript, Vite. UI framework: Preact with `@preact/signals` (ADR 0014). Screen drawing uses Canvas 2D and WebGL |
| Render module | Rust (wasm). Runs on the main thread in the browser, natively on the command line. Makes the layout and the draw data, and writes SVG (ADR 0007, ADR 0013) |
| Computational core | Rust. wasm-bindgen for the browser, a native build for the command line |
| wasm modules | Five modules. Loaded at startup: compute (in the compute worker), render (on the main thread), and language service (in the language service worker). Loaded the first time the user exports: export-pdf and export-png. Each module and the whole startup download have a size budget, checked in CI (ADR 0013) |
| Command language | Hand-written recursive-descent parser (one-to-one with the EBNF in language.md Section 3). The same parser is used for checking, execution, the language service, and the command-line tool |
| Command line and editor | CodeMirror 6 (lightweight and easy to extend with a custom language. Monaco, used by VS Code, is several MB and conflicts with the 2-second startup target) |
| Language service protocol | Follows LSP (Language Server Protocol). In the browser, it is used through worker messages. External editors use it through `figlab lsp` |
| Numerics | Math functions: the `libm` crate (so the browser and command-line versions give identical results). Fitting: Levenberg–Marquardt, a fork of the Rust `levenberg-marquardt` crate 0.15 (a port of MINPACK `lmder`) with cmpfit-style bounds, kept in figlab-core (ADR 0015) |
| Text shaping | harfrust (the HarfBuzz project's Rust port), with skrifa for font data and glyph outlines (ADR 0010) |
| Export | SVG: written by figlab, in the render module. PDF: pdf-writer, with font subsetting by subsetter (ADR 0010), in the export-pdf module. PNG: tiny-skia, in the export-png module. export-pdf and export-png are separate wasm modules (ADR 0013). All are pure Rust and work both in wasm and natively |
| Import | CSV: the `csv` crate + `encoding_rs` (Shift_JIS support). Parquet (v1): [To confirm] the `parquet` crate or a JavaScript reader |

## 5. Data model

### 5.1 Arrays

| Attribute | Description |
|---|---|
| Name / path | Of the form `root.sample1.intensity` (separated by `.`). Naming rules are in language.md 2.3 (case-sensitive, but names that differ only in case cannot exist in the same folder) |
| Type | float64 / float32 / integers (8–64 bit, signed and unsigned) / complex128 / date-time / string |
| Dimensions | 1–4. [Proposal] The data model supports up to 4 dimensions; the UI (tables, graphs) targets 1D/2D. Arrays with 3 or more dimensions are displayed as 2D slices |
| Coordinates per dimension | Start, step, unit. "Not set" is a separate state from "set" (language.md 4.3). Used for heatmap axis values and for the x values of 1D data that has no x array |
| Data unit | String |
| Dimension labels | Labels for each row/column (optional) |
| Note | Free text. The source file name and import settings are recorded automatically |

- When coordinates are set, point 0 is at `start`. Each later point `i` is at `start + i * step`. Setting a start of 0 and a step of 1 still counts as setting coordinates.
- The data unit and the coordinate unit are independent. For example, a spectrum can have values in counts and coordinates in meV.
- Missing values are represented by floating-point NaN. They keep their positions in the array. Integer types have no missing values.
- NaN points are not drawn, and lines break there (an option connects across them instead).

### 5.2 Folders and variables

- Folders can be nested. There is a "current folder"; arrays and variables written by name alone are looked up there (changed with `cd`).
- The current folder starts at `root`. A bare name searches only that folder. Paths such as `scan.time` start there too. Graph traces keep the resolved path, such as `root.data.scan.time`, so changing folders does not change the trace.
- A folder and an array cannot share a name. A source registration is separate (language.md 5.4). When a command replaces a folder, it clears its contents. If that removes the current folder, the new folder becomes current.
- Import checks all column names before storing any arrays. Duplicate array names fail even with `replace=true`. That option only replaces existing arrays in the destination. Quick Plot assigns distinct names to repeated source labels (Section 10).
- Besides arrays, folders can hold numeric and string variables. Variables are saved in the project too.
- The results of a fit are also created as a folder (6.5).

## 6. Calculation (command language)

### 6.1 Principles

- **A custom syntax that is easy to write and read.** The main concepts are arrays, folders, and coordinates (Section 5).
- **Strict, unambiguous syntax.** The kind of statement is determined by its first word, and there is no implicit behavior.
- **The formal definition has exactly two sources: language.md and `spec/commands.json` (the table of commands and functions).** The parser, completion, help, and checking tools are all built from these two.

### 6.2 Examples

```figc
mkdir sample1
cd sample1
source raw                                        // register the source folder (a folder picker opens the first time)
load "scan01.csv" from=raw format=csv header=1    // create one array per column
array norm = intensity / max(intensity)           // define an array
array model = exp(-ramp(200, start=0, step=0.05, unit="meV") / 2.5)
norm[0..9] = nan                                  // overwrite points 0 to 9 (both ends included)
let peak = max(intensity[x=1.0..2.0])             // maximum where the coordinate is 1.0 to 2.0
peak                                              // show the value
```

There are six kinds of statements, determined by the first word.

| Form | Meaning |
|---|---|
| `let k = expr` | Define a variable (replace it if it exists) |
| `array w = expr` | Define an array (replace it if it exists). Its shape and coordinates come from the result of the expression |
| `w = expr`, `w[0..9] = expr` | Overwrite values of an existing array. Its shape does not change |
| `command args key=value …` | Operations such as import, graphs, and fitting |
| `for var in collection do` … `end` | Repeat (6.2.1) |
| An expression alone | Show its value |

Function definitions (`fn`) are written in user function files (6.4).

#### 6.2.1 Loops

Use `for` to apply the same processing to several data sets. Only integer ranges, lists, lists of folders, and lists of arrays can be iterated (language.md 5.5).

```figc
load "scan*.csv" from=raw format=csv header=1 into=root.scans   // one folder per file
graph fig1 width=60mm height=45mm
for d in folders(root.scans) do
    array d.norm = d.intensity / max(d.intensity)
    fit d.norm vs d.energy model=gauss into=d.peakfit
    plot fig1 d.norm vs d.energy as=nameof(d)
end
```

### 6.3 Strictness

Details are in language.md Sections 1, 4, and 5.

- Names are created only by `let`, `array`, `fn`, and commands that create names. Assigning to a name that does not exist is an error.
- Expressions operate on whole arrays. Operations between arrays of different shapes, or with conflicting coordinates that are set, are errors (operations with scalars are allowed).
- No implicit type conversion. Out-of-range indices, unknown options, and repeated options are errors.
- Confusing expressions (mixing `and` and `or`, chained comparisons) cannot be written without parentheses.
- A long statement continues on lines indented deeper than its first line. The body of a `for` is indented by 4 spaces (language.md 2.1).
- The only loop is `for` over a collection of known size. There is no `while`.

### 6.4 User functions

`fn` defines a function consisting of a single expression. Functions are written in `.figf` files in the project's `procedures/` folder and edited in the built-in editor. They can be used as soon as the file is saved.

```figf
fn linbg(x | a, b) = a + b*x
fn gauss2(x | a1, c1, w1, a2, c2, w2) =
    a1*exp(-((x - c1)/w1)^2) + a2*exp(-((x - c2)/w2)^2)
```

- Inputs come before `|` and parameters after it. Because parameters are declared, a typo is reported as an undefined name.
- Functions are pure: they cannot refer to arrays or variables in folders. Recursion is not allowed.

### 6.5 Curve fitting

```figc
fit intensity vs energy model=gauss into=fit1
fit intensity vs energy model=gauss2
    init=(a1=1, c1=0.5, w1=0.1, a2=0.5, c2=1.2, w2=0.1)
    fix=[c1] range=0.5..3.0 into=fit2
fit decay vs time model=expdecay bounds=(tau=0..inf) sigma=err into=fit3
plot fig1 fit2.curve vs energy style=line color=red
let pos = fit2.c1
```

| Option | Description |
|---|---|
| `model` | A built-in model, or an `fn` with `\|` |
| `vs` | The independent-variable array (if left out, the coordinates of y are used) |
| `init` | Initial parameter values. Optional for built-in models, which use [initial estimates](fit-models.md) from the data |
| `fix` | Parameters to hold fixed |
| `bounds` | Parameter bounds, written as ranges (`tau=0..inf`) |
| `range`, `points` | The part of the data used for the fit (a coordinate range, or a range of point indices). In the GUI, set from cursors or a selection on the graph |
| `sigma` | An array of per-point standard deviations (used as weights) |
| `maxiter` | Maximum number of iterations |
| `into` | The folder that receives the results (required) |

Built-in models (formulas are written in command-language syntax; `help <model>` shows the formula, parameter descriptions, and derived quantities, 6.8):

| Model | Formula | Parameters |
|---|---|---|
| `line(x \| a, b)` | `a + b*x` | a: intercept, b: slope |
| `poly2`–`poly9` (e.g. `poly3(x \| c0, c1, c2, c3)`) | `c0 + c1*x + c2*x^2 + c3*x^3` | ck: coefficient of degree k |
| `gauss(x \| y0, a, x0, w)` | `y0 + a*exp(-((x - x0)/w)^2)` | y0: baseline, a: height, x0: center, w: width (√2 times the standard deviation σ; FWHM is `2*sqrt(ln(2))*w`, about 1.665w) |
| `lor(x \| y0, a, x0, w)` | `y0 + a/(1 + ((x - x0)/w)^2)` | y0, a, x0 as in gauss. w: half width at half maximum |
| `voigt(x \| y0, a, x0, wg, wl)` | `y0 + a*voigtpeak(x - x0, wg, wl)` | wg: width of the Gaussian component (same definition as w in gauss), wl: half width at half maximum of the Lorentzian component. `voigtpeak` is the Voigt function normalized to 1 at its center; it equals gauss as wl→0 and lor as wg→0 |
| `expdecay(x \| y0, a, tau)` | `y0 + a*exp(-x/tau)` | tau: time constant |
| `dblexp(x \| y0, a1, tau1, a2, tau2)` | `y0 + a1*exp(-x/tau1) + a2*exp(-x/tau2)` | Amplitudes and time constants of the two components |
| `power(x \| y0, a, p)` | `y0 + a*x^p` | p: exponent |
| `sine(x \| y0, a, f, phi)` | `y0 + a*sin(2*pi*f*x + phi)` | f: frequency (in units of 1/x), phi: phase (rad) |
| `sigmoid(x \| y0, a, x0, w)` | `y0 + a/(1 + exp(-(x - x0)/w))` | x0: midpoint of the transition, w: width of the transition |
| `lognormal(x \| y0, a, x0, w)` | `y0 + a*exp(-(ln(x/x0)/w)^2)` | x0: center, w: width in log space. Only for x > 0 |

The folder given by `into` receives:

| Name | Content |
|---|---|
| `fit2.c1`, etc. | Parameter values (one variable per parameter) |
| `fit2.err.c1`, etc. | Parameter errors |
| `fit2.covar` | Covariance matrix (dimension labels are the parameter names) |
| `fit2.curve` | The model curve, with the same number of points as y |
| `fit2.model_name`, `fit2.range_min`, `fit2.range_max` | Built-in model name and both limits of the requested interval in data units. For open ends use the smallest or largest included X. |
| `fit2.resid` | Residuals (NaN outside the fit range) |
| `fit2.chisq`, `fit2.chisq_red`, `fit2.npts`, `fit2.iterations`, `fit2.converged` | χ², χ² divided by the degrees of freedom, number of points used, number of iterations, whether the fit converged |

- A summary of the results (parameters ± errors, χ², etc.) is also written to the history.
- The fit dialog lets the user do the following; running it records the command in the history.
  - Choose the model, data, range, and weights
  - Edit initial values, fixed parameters, and bounds in a table
  - Overlay the model curve at the initial values on the graph to check it
- A parameter that ends on a bound stays exactly on it, and its error is 0. The degrees of freedom are the number of points minus the number of free parameters that are not on a bound (ADR 0015).
- For the solver, select finite sample pairs in the requested range. Pass one positive finite `sigma` per selected sample if weights are used. The solver minimizes the sum of squared residuals divided by their respective variances. Report each residual as the observation minus the fitted value, in the original data unit.
- A lower bound must be smaller than the upper bound after applying model constraints (E5012). The solver requires finite starting values inside the bounds, including endpoints (E5013). Both checks include fixed parameters. Parameter indices in these messages start at zero.
- Provide at least one sample and at least as many samples as free parameters. Invalid input, a nonfinite initial sum of squares or a fit above the memory budget gives E5014. Check the sample buffers, Jacobian and parameter matrices before allocating them.
- The default limit is 200 Jacobian evaluations. The final covariance calculation does not count toward the limit. On non-convergence, keep the last accepted parameters. If all parameters are fixed, evaluate the model once and report zero iterations.
- The solver uses analytic gradients for built-in models. For forward differences, step backward near an upper bound. Reduce the step when necessary to stay in the interval. Use relative roundoff when snapping to a bound, including for very small parameters near zero.
- Compute covariance by a pivoted QR factorization of the final weighted Jacobian. Scale its columns before checking the rank so changes in units do not affect the test. Set the rows and columns for fixed and bound parameters to zero. The remaining entries and errors are NaN when the Jacobian lacks full rank or there are no degrees of freedom. With no degrees of freedom, χ²_red is also NaN.
- [To confirm] With `sigma`, the M3 solver scales parameter errors by √χ²_red as in the unweighted case. The choice between absolute and scaled errors for the command is open.
- The [numeric tests](../tests/numeric/README.md) check the certified values of NIST StRD for nonlinear regression.
- Out of scope: global fits that share parameters across data sets, and confidence bands of the fitted curve, are left for future consideration.

#### 6.5.1 Quick Fit

A feature for fitting quickly on the graph during Quick Plot and checking the parameters. It uses the same computation as the `fit` command.

Operation:

1. **Select a range.** Hold the `F` key and drag on the graph to select the range used for the fit. If no range is selected, the whole visible range is used.
2. **Choose a model.** Choose from a small menu of built-in models (gauss, lor, voigt, line, expdecay, etc.). The model used last is listed first.
3. **See the result at once.** Initial values are estimated automatically and the fit runs. The curve is drawn on the graph, and the parameters are shown next to it.
4. **Move the range to refit.** Dragging an edge of the range updates the result.
5. When there are several series, the series to fit is chosen in the Quick Fit section of the Quick Plot panel (12.2). By default it is the first visible series.

Parameter display:

```
gauss   range x = 1.20 … 2.80 meV (412 points)
  y0    = 102.3 ± 1.8       counts
  a     = 5310 ± 40         counts
  x0    = 1.9842 ± 0.0011   meV
  w     = 0.1503 ± 0.0016   meV
  ──────────────
  fwhm  = 0.2503 ± 0.0027   meV
  area  = 1414 ± 18         counts·meV
  χ²_red = 1.08   converged (12 iterations)   [Copy]  [Edit initial values]
```

- **Units**: determined from the column units (the unit row detected at import, 10.1) and the model's definition ("same unit as x", "same unit as y"). Not shown for columns whose unit is unknown.
- **Digits**: values are rounded to match the error given to 2 significant digits.
- **Derived quantities**: quantities from the model's help (6.8), such as FWHM and area, are shown. Their errors are computed from the covariance matrix and the gradient (numerical derivative) of the quantity's formula.
- **Copy**: copies as tab-separated text that can be pasted into a spreadsheet (name, value, error, unit), or in the form `x0 = 1.9842(11) meV`.
- **Weights**: if an error column for y was imported, the user can choose whether to use it as weights. Otherwise the fit is unweighted.
- **When the fit does not converge**: a warning is shown, and initial values can be edited in the parameter table to retry (Edit initial values). The curve at the initial values can also be overlaid to check them.

In the M3 browser app, Quick Fit works on line plots. Use the original
finite X and Y pairs in the closed X interval, regardless of decimation or
log display. Date-time X uses seconds from the time origin. If a column of
standard deviations is selected, each included pair needs a finite, positive
standard deviation. Dragging an edge commits the range on release. The arrow
keys also adjust the edges. **Use visible range** follows the current view again.

The compute worker accepts up to 64 KiB of fit options. It reserves up to
256 MB of the remaining memory budget for the fit. If the selected samples
do not fit, it asks for a smaller range. Only the most recent request updates
the panel and curve. **Copy** uses full precision in the TSV. SVG includes
the fitted curve when its series is visible. Initial-value previews and
range controls are temporary. While editing initial values, a range change
keeps the draft. Retry uses the new range. Cancel returns to automatic
starts if the range has changed. A replaced fit that has not started is skipped.
A fit already running in wasm finishes before the next worker request.

- **History** (M4): Quick Fit is also recorded as a `fit … into=fit1` command. When saved as a project, the results (`fit1.x0`, etc.) are kept. When the range is dragged and the fit rerun many times, only the last result is recorded.
- **Scope**: the MVP only fits a single built-in model. Fitting several peaks at once (choosing the number of peaks, a linear background, etc.) is left for the future. Good initial values are hard to estimate automatically for these fits.

In M4, a Quick Fit records the accepted `fit` and a `style` command that binds the result folder to the trace.
The line trace stores the absolute result folder path in its optional `overlay` field.
The compute worker looks up the model by `model_name` and reads the parameters by name.
Each export uses the current values. A refit in the same folder updates the curve without another binding.
A hidden trace hides its overlay. Clearing the binding removes the field and keeps the fit results.
Saving and opening a project both check the folder, model, range and parameters.
Binding a fit and saving or opening a project also check that all traces on a calendar
axis still use the same date-time X array and saved origin.
Sample the model at 1,025 points from `range_min` to `range_max` with the [Quick Fit sampling rule](replay.md#fit-overlays).
The sampled overlay and the fitted values in `curve` serve different purposes.
For a date-time X column, ranges and time parameters use seconds from its first valid timestamp, even when it lies outside the selection.

### 6.6 History

- The history records, in time order, every command that runs. It also records the matching command for every GUI operation. The history is saved in the project in the canonical format (language.md 10.3).
- A line in the history can be selected and re-run.
- [Quick Plot replay](replay.md) defines the command sequence, source binding, commit order, coalescing and comparisons for each action.

### 6.7 Verification by AI

Details are in language.md Section 10.

- The computational core is also built as the native command-line tool `figlab`. Without a browser, it can:
  - check syntax, names, and types (`figlab check`)
  - run commands (`figlab run`)
  - format files in the canonical format (`figlab fmt`)
  - run the conformance tests (`figlab test`)
- The definitions of commands and functions are published in machine-readable form as `commands.json`. AI can read it to write commands and verify them with `figlab check`.
- Errors are reported in a fixed format: `<file>:<line>:<column>: <code>: <message>`.

Both `figlab check` and `figlab run` can open a saved project (Section 11).
`check` uses the same static checks as the editor.
`run --dry-run` evaluates commands and renders exports in memory without writing files.
See [language.md 10.2](language.md#102-command-line-tool-figlab) for path resolution and exit status.

#### 6.7.1 CSV to SVG in M2

The [M2 example](../tests/lang/m2/README.md) runs the same plot on the command line and on the published page ([#42](https://github.com/maisal/figlab/issues/42)).
The script registers its input folder and creates its graph explicitly. This lets it run without a saved project or a folder picker.

**Command line.** `figlab run <script.figc> --project <dir>` starts a new session in memory.
The script path is relative to the caller's working directory unless it is absolute.
The existing directory `<dir>` holds the source folders and receives the exports.
The CLI rejects symbolic links at a source folder, CSV file or SVG destination.
If the script, project directory or bundled Arimo font cannot be opened, the CLI reports E5007 at line 1, column 1.
The message names the file or directory that failed.
Each run uses a new temporary file for each export. If the temporary name is taken, the CLI tries another name in the project directory.
Only a complete write can replace an existing writable SVG.
On Unix, the CLI requests mode `0600` for both new and replacement exports to keep measurement data private.
The process umask can restrict these permissions further.
The M2 example has no project manifest. Each run starts in an empty `root` with no graphs or sources.

If the CLI cannot render a figure as SVG, it reports E5007 at the output file name in `export`.
For example, M2 cannot select line points when x is out of ascending order (9.3).
The message gives the reason. Any previous SVG stays in place.

The parser accepts the full grammar. In M2 the runner supports the following forms.
For the current detection rules, formats and wildcard imports, see [Section 10](#10-import).
Use simple names and quoted file names without directory components or wildcards.
Give `from` a source name, `format` and `style` a bare word, and the other options literal values.
Options follow the positional arguments in any order. Only the canonical format puts them in the order in `commands.json` (language.md 10.3).

| Form | Effect and options in M2 |
|---|---|
| `source name` | Register the existing subfolder `<dir>/<name>` under that name. Repeating the registration keeps the binding. |
| `load "file.csv" from=name` | Read one UTF-8, comma-separated file from the registered source. Skip a leading BOM. Use one header row of valid names and one numeric array per column in `root`. Accept explicit `format=csv` and `header=1`. |
| `graph name width=60mm height=45mm` | Create an empty graph. Supply both plot dimensions as length literals. Omitting either dimension gives E5011 at `graph` in M2. The example uses 60 mm by 45 mm. |
| `plot name y vs x` | Add a line to an existing graph using two numeric columns of equal length. Use the y name as the trace ID. Accept explicit `style=line`. |
| `export name "file.svg"` | Write the graph as SVG to `<dir>/file.svg`. No export options run in M2. |

`load`, `graph` and `plot` also accept `replace=true` or `replace=false`. A duplicate name gives E3008 unless replacement is requested.
Report E3008 at the file name for `load`, the graph name for `graph` and the y name for `plot`.

A statement outside the M2 command subset gives E5011 (language.md Section 8).
For a parsed command, the runner checks for argument errors first. It uses this order.

1. Check the positional argument count (E4003). Check option names in source order for unknown names (E4001) and duplicates (E4002).
   Then check for missing required options (E4006), such as a missing `from`.
2. Check positional values before option values, each in source order.
   Check literal types (E4004) and allowed values (E4005). A positional `..` outside `cd` gives E4008.
3. Check whether the build supports this command form and its options (E5011).
4. Resolve names and run the command. An unregistered source or missing graph gives E3001.

For `plot`, look up y first, then x. Check that the arrays have equal lengths before looking up the graph.
Different lengths give E5003 at x. A later `load` can replace one array of an existing trace.
If its length no longer matches the other array, `export` gives E5003 at the graph name before writing the file.

`source` checks its directory when it runs. A missing or inaccessible directory or a path to a file gives E5007 at the source name.
An unreadable or malformed CSV gives E5007 at the file name in `load`. A failed write gives E5007 at the file name in `export`.
The runner stops at the first error with a nonzero exit status. The failed statement has no effect. A successful run exits with status zero.

**Browser.** Drop the same file into a fresh session. The dropped `File` supplies the input directly (Section 10).
No folder permission is needed. For the two-column example, use the first column as x and the second as y.
Create the same graph and trace as the script, then offer the SVG as a download.
The M2 page accepts a UTF-8 CSV with a header and at least two numeric columns.
Use the first column for x and the second for y. The x values must be in ascending order (9.3).
The file picker and drop area use the same path. Ask the user to retry a drop made while busy.
Show an error if import fails. Keep the previous plot available and allow another file.
M3 extends the browser path with automatic table detection (10.1) and column selection (12.2).
The command-line fixture still uses the strict M2 reader.

**Shared figure.** Plot `signal` against `time` in a 60 mm by 45 mm plot area. Margins for text increase the total SVG size.
Use linear bottom and left axes with automatic ranges and ticks. Label them `time` and `signal` respectively.
Use Arimo Regular at 9 pt for axis labels and 8 pt for tick labels. Draw a solid black 1 pt line without markers.
Leave the legend out of the M2 drawing. Keep labels as SVG `<text>`.
Select line points at 1200 dpi for SVG (9.3), independent of the screen size. This leaves the output in vector form.
The downloaded SVG and the CLI file must match byte for byte, even after resizing the window.

### 6.8 Help

Descriptions of commands, built-in functions, fit models, and user functions can be viewed with the same content everywhere.

- Running `help <name>` on the command line shows it in the help panel (e.g. `help gauss`, `help fit`). `help` alone shows a list.
- The same content is shown while choosing a completion candidate and when choosing a model in the fit dialog.
- The command-line tool shows it with `figlab help <name>` (with `--json` for machine-readable output).

The help for a fit model shows:

- The formula (in command-language syntax and as typeset math)
- The meaning, unit ("same unit as x", etc.), and constraints (`w > 0`, etc.) of each parameter
- How initial values are estimated automatically
- Derived quantities (e.g. for gauss, FWHM `2*sqrt(ln(2))*w` and area `a*w*sqrt(pi)`)

All of this is kept in `commands.json`. The formulas of built-in models are written in command-language syntax. The conformance tests check them against the implementation. So the formula in the help always matches the actual computation.

For user functions, the `///` comments written just before the function become its help (language.md Section 6).

```figf
/// Sum of two Gaussian peaks
/// a1: height of the first peak
/// c1: center of the first peak
/// w1: width of the first peak
fn gauss2(x | a1, c1, w1, a2, c2, w2) =
    a1*exp(-((x - c1)/w1)^2) + a2*exp(-((x - c2)/w2)^2)
```

## 7. Tables

- Several arrays are shown side by side as columns. 2D arrays are expanded into several columns. Coordinates can also be shown as a column.
- The table uses virtual scrolling (only the visible rows are fetched from the compute worker), so scrolling stays smooth even with 10 million rows.
- **Table** shows Quick Plot columns in file order, then the other arrays in the project. A matrix has one column per X index. Turn on **Coordinates** to see a vector’s X values, the Y values of each matrix and its X coordinates in the headings. Coordinates and complex values are read only. Column headings keep the source labels and units. The index starts at 0 as in the command language.
- Show numbers with enough digits to recover their values. Keep signed zero and infinities. Mark missing samples with a dash. Show the original date and time in the table with a `T` separator in both axis modes.
- Only the visible window or a bounded selection for copying crosses to the main thread. The scroll bar can cover 10 million rows. Enter an index and choose **Go** to locate an exact sample. Closing the table leaves the selected traces and the SVG unchanged.
- While a dialog is open, ignore file drops. Shorten text over 1024 UTF-16 code units in the table and its tooltips with an ellipsis. Keep the full text in the worker.
- A table request can include up to 256 rows, 64 columns and 8 MiB of text cells in UTF-8. The same limits apply to clipboard data. The generated commands must fit in 8 MiB. If the text exceeds this limit, report E5007 and keep the graph available.
- Editing a cell runs the matching assignment command (`w[12] = 3.4`) and records it in the history.
- Copy and paste with spreadsheet software works (tab-separated text). Pasting into an empty column creates a new array and records the matching command in the history. See [table edits and clipboard formats](replay.md#pasting-text).

## 8. Graphs

### 8.1 Graph model and commands

A graph is represented as JSON. This JSON is also the storage format.
The [graph schema](../spec/schema/graph.schema.json) covers xy lines with linear, calendar or log axes.
The [M2 example](../tests/graph/figure.json) uses automatic ranges.
The example below shows more of the planned format.

```json
{
  "id": "fig1",
  "size": { "plotWidth": "60mm", "plotHeight": "45mm", "margins": "auto" },
  "font": { "family": "Arimo", "size": "9pt", "tickSize": "8pt" },
  "axes": {
    "left":   { "position": "left",   "scale": "linear", "range": [0, 50],  "label": "Intensity (arb. units)" },
    "bottom": { "position": "bottom", "scale": "log",    "range": [-1, 2], "label": "\\it{E} (meV)" }
  },
  "traces": [
    {
      "id": "norm", "type": "xy", "y": "root.sample1.norm", "x": "root.sample1.energy",
      "xAxis": "bottom", "yAxis": "left",
      "style": { "mode": "markers", "marker": "circle", "size": "3pt", "color": "#000000" },
      "overrides": [ { "index": [10, 10], "style": { "color": "#d62728" } } ]
    }
  ],
  "legend": { "position": "top_right" },
  "annotations": []
}
```

- Sizes are given in physical units (mm / pt / in / cm). The size is set for the **plot area**, not for the whole figure. This keeps axis lengths the same across figures.
- Graph commands always name the target graph (an implicit "front graph" is never used).

In M2, use positive lengths for plot dimensions, stroke widths and font sizes.
Use `font.size` for axis labels and `font.tickSize` for tick labels.
Keep the length literals in JSON. Convert them to finite values in pt for layout.
The first trace fills empty axis labels with the local names of its x and y arrays.
Keep the full paths starting with `root.` in the trace. The caller resolves these paths and checks array lengths.
The graph stores no samples or temporary view settings.
In M3, apply both axis ranges together (12.3.4). Store log limits as base-ten exponents.
The single-axis `range` option uses data units. For example, the range from 0.1 to 100 in a log command gives the stored range [-1, 2].
The two-axis `xlimits` and `ylimits` options use the stored plot coordinates directly.

For Quick Plot, lines on the same axes share one automatic range per axis.
The caller can set a shared axis label in `createGraph` before adding the lines.
An optional `axes.xTimeOrigin` is the Unix second at x = 0, a whole number from -62135596800 to 253402300799 (years 1 to 9999).
Its presence requests calendar labels on the bottom axis. The numeric mapping is linear.
The screen and SVG use the same labels. For a single day, show the date in the axis title and the time on each tick.
Across midnight, include the date in the tick labels. Longer spans use calendar days, months or years.
Use the calendar as entered without a local time zone conversion.
Store each line color in `style.color` as `#rrggbb` with lowercase hex digits.
The Quick Plot palette starts with black for the first series, then blue, orange,
green, red, purple, brown, pink, gray, olive and cyan, in drawing order.
Repeat the palette after cyan. Use the values in [commands.json](../spec/commands.json).
An explicit color stays with its trace, including across missing samples.

The [operation types](../web/src/graph.ts) match `#/$defs/operation` in the graph schema.
The browser and CLI both call `figlab_graph::apply` ([ADR 0016](adr/0016-graph-operations-in-rust.md)).

- `createGraph` takes a graph. `addTrace` takes a graph ID and a trace. Both take a boolean `replace`.
  A graph ID must be unique in the model. A trace ID must be unique within its graph.
  Graph IDs are file names in the same `graphs/` folder (11.1). IDs that differ only in case give E3003 even with `replace=true`.
  Lookup is case-sensitive.
  Reusing an ID gives E3008 unless `replace` is true. Replacing a trace preserves its drawing position.
- `removeGraph` takes a graph ID. `removeTrace` takes a graph ID and a trace ID. Both can undo additions.
  Operations on missing targets give E3001.
- Success returns a new model and an inverse operation. The inverse restores the previous settings and drawing order.
  The model is a list of graphs sorted by ID. A failed operation leaves it unchanged.

```figc
graph fig1 width=60mm height=45mm font="Arimo" fontsize=9pt
plot fig1 norm vs energy style=markers marker=circle size=3pt
plot fig1 model style=line color=gray dash=dashed
style fig1 norm[10] color=red                  // change the color of point 10 only
style fig1 norm[20..29] marker=square          // change the marker of points 20 to 29
axis fig1 bottom scale=log range=0.1..100 label="\it{E} (meV)"
axis fig1 left range=auto label="Intensity (arb. units)" tickdir=inward
legend fig1 position=top_right frame=false
export fig1 "fig1.pdf"                         // the format is determined by the extension
```

### 8.2 Traces (series)

| Type | Command | Description | Phase [Proposal] |
|---|---|---|---|
| xy | `plot` | Lines, markers, lines + markers, sticks, steps, bars | MVP |
| Bars per category | `plot … style=bars` | Bar chart where x is a string column or an array with dimension labels (8.3.1) | MVP |
| Histogram | `plot` | Draws an array made with `array h = histogram(w, bins=50)` as bars or steps | MVP |
| image | `image` | Heatmap of a 2D array. Color map and color range (linear / log) can be set. The default color map is viridis (CC0). Others, such as turbo (Apache-2.0, listed in the third-party notices) and gray, can be chosen | MVP |
| Color bar | `colorbar` | Shows the color mapping of an image or of value-dependent colors | MVP |
| Error bars | option of `plot` | ± given as separate arrays, a constant, or a percentage | MVP (needed by the acceptance figures) |
| Fill | option of `plot` | To zero, or to another trace | v1 |
| Contours | | Contours of a 2D array | Future |
| Waterfall | | Draws each row of a 2D array with an offset | Future |
| Box plot | | Distribution of values per category (drawn on a category axis) | Future |

Per-trace settings:

- Style: line color, width, and type (solid, dashed, etc.); marker shape, size, fill, edge color and width; opacity
- Style overrides for single points (`style fig1 norm[10] …`). This covers the draft's "change only specific markers within the same series"
- [Proposal] v1: value-dependent color and size. The values of another array are mapped to a color map or to sizes
- [Proposal] v1: offset and scale factor (e.g. stacked spectra)
- The name shown in the legend, and whether it appears in the legend
- Whether the trace is drawn (`style fig1 norm visible=false` keeps it in the graph without drawing it). This is a graph setting, separate from the temporary toggle by clicking the legend (12.3.3)
- Whether the trace is rasterized on export (9.3)

### 8.3 Axes

- Position: left, right, bottom, top. [Proposal] v1: extra axes at any position. The length of an axis can be set as a fraction of the plot area. This allows stacked panels in one graph
- Scale: linear, log and category (8.3.1). A time axis uses linear spacing with calendar labels (M3).
- Range: automatic, manual, reversed
- Ticks: automatic major and minor ticks, manual ticks (values and labels given as arrays), direction (in, out, both), length, width, mirroring on the opposite side
- Tick labels: number of digits, exponent notation (`10^3` / `1e3` / a common `×10^3` moved into the axis label). Negative numbers use the minus sign "−" (U+2212)
- Colors of the axis line, ticks, tick labels, and axis label (e.g. a right axis in the color of its trace)
- Grid lines, zero line

#### 8.3.1 Category axes

An axis for drawing values per string category (e.g. counts per category).

```figc
array n = count(sample)                      // counts per category; category names go into the dimension labels
plot fig1 n style=bars                       // an array with dimension labels, so x becomes a category axis
plot fig1 yield vs material style=bars       // material is a string array
axis fig1 bottom order=["Fe", "Co", "Ni"] ticklabel_angle=45
```

- **When an axis becomes a category axis**: only in two cases. One is when a string array is given as x (or y). The other is when an array with dimension labels is plotted without `vs`. Numeric columns are always drawn on numeric axes. They are never treated as categories without notice.
- **Order** (`order`): order of appearance in the data (default), by name (`order=name`), by value, descending (`order=value`), or explicit with `order=[…]`.
- **Labels**: long labels can be rotated (`ticklabel_angle`) and wrapped.
- **Several series**: several series on the same category axis are drawn as grouped bars, or stacked (`barmode=group|stack`).
- **Aggregation functions**: `count(string array)` returns the count per category as an array with dimension labels (MVP). Per-category mean and standard deviation (e.g. `groupmean(values, categories)`, `groupstd(values, categories)`) are added in v1 so that mean ± standard deviation bar charts can be drawn.
- **Not allowed**: log scale, fitting, and coordinate ranges on a category axis are errors.
- Histograms of numeric data (`histogram(w, bins=50)`) use numeric axes.

`count` skips missing strings and compares all other strings exactly, including case and spaces.
The result has one count and one dimension label per distinct string, in order of first appearance.
If all strings are missing, the result and its labels are empty.

`histogram` counts finite values only. Use a positive number of equal-width bins from the smallest to the largest finite value.
For a constant value `v`, use the interval from `v - 0.5` to `v + 0.5`.
An internal boundary belongs to the bin on its right. Include the upper end in the last bin. Keep empty bins.
The result has coordinates at the bin centers. The step is the bin width and the coordinate unit is the input data unit.
Report an error for no finite values or when the width, boundaries or distinct centers cannot be represented.
Each center must be finite when computed as `start + index * step`.
Both functions check the memory budget in Section 13 before allocating their results.

In Quick Plot, store the bar type in `axes.bars.kind` and use `style.mode="bars"` on each trace.
A graph with bar settings accepts only bar traces. A graph without them accepts only lines.
Either graph can be empty. A histogram accepts at most one trace.
Check this when reading a graph and when adding or replacing a trace. A mismatched style gives E4005.
For `group`, `stack` and `count`, keep the ordered tick labels in `axes.bars.labels`.
Space the categories evenly, with half a step at each end. Wrap a label at a space if it fits on two lines.
Rotate longer labels and thin crowded ticks at regular intervals. Hover shows the full label.
Leave 15% of the category spacing on each side of the bars.
Skip rows with a missing X. For repeated categories, put each row's bars side by side in file order.
A missing or infinite Y leaves its slot empty. Stack positive and negative values separately from zero.
For value order, sort by the count or by the first selected Y, largest first. Use the largest finite Y for repeated categories.
Put categories with no finite Y last. Keep the order of first appearance on ties.
For a custom order, list each distinct name exactly once on its own line. A final newline is optional.
Write `\n` for a line break, `\r` for a carriage return and `\\` for a backslash. Keep spaces intact.
A category X has no log scale, coordinate range or fit (E5010).

For `histogram`, keep the bin count in `axes.bars.bins` and the numeric width in `axes.bars.width`.
Draw the bars from zero with touching edges. A histogram keeps numeric zoom and pan.
On a log axis, skip nonpositive centers or heights and clip a zero baseline to the plot.
For category counts and histograms both trace paths refer to the input column.
The worker computes the plotted coordinates and counts, and keeps the original rows available for the table.
Quick Plot transfers at most 100,000 bars and 256 KiB of distinct category names.
Larger charts give E5007 and leave the previous graph available.

### 8.4 Text formatting

Text in labels, legends, and annotations is written in a simple LaTeX-like notation. figlab converts it into glyph runs itself, so text stays text in exported SVG/PDF and can be edited in Illustrator.

| Notation | Meaning |
|---|---|
| `x^{2}` / `S_{n}` | Superscript / subscript (`^` and `_` must always be followed by `{…}`) |
| `\alpha`, `\Delta`, `\AA` | Greek letters and symbols (e.g. Å). Unicode characters can also be written directly |
| `\it{…}` / `\bf{…}` | Italic / bold |
| `\size{12}{…}` | Changes the font size of that part only (pt) |
| `\font{Times}{…}` | Changes the font of that part only |
| `\trace{norm}` | Draws the symbol of a trace in a legend |
| `\\`, `\{`, `\}`, `\^`, `\_` | The literal characters |

- Inside command strings, `\` has no special meaning, so it can be written as is (`label="\it{E} (meV)"`).
- Unknown `\` commands and `^` / `_` without `{…}` are errors.
- [Proposal] Future: full math typesetting (rendered with MathJax and exported as paths).

### 8.5 Legends and annotations

- Legend: generated from the traces; its text can be edited freely. Its position is given by a word such as `top_right` or as a fraction of the plot area.
- [Proposal] v1: annotations
  - Text boxes
  - Tags (labels attached to a point of a trace that move with the data; can have an arrow)
  - Lines, arrows, rectangles, ellipses
  - Positions can be given in data coordinates, as fractions of the plot area, or in physical units

### 8.6 Pages (multi-panel figures) and insets

[Proposal] v1

- Page: several graphs placed in physical units, with labels such as (a), (b), (c).
- Inset: a graph placed inside another graph.

### 8.7 Style templates

[Proposal] MVP (moved up from v1 because it is central to preparing a figure, 1.2). A JSON file that bundles settings such as axis line width, fonts, tick direction, and marker size is applied to a graph. It is applied as a set of graph operations, so it can be undone and is recorded in the history. Templates are stored in the project and can be exported as files for use in other projects.

## 9. Rendering and export

### 9.1 Pipeline

Graph model → layout (in pt) → draw data (a list of lines, markers, text, and images) → each output. The Rust render module makes the layout and the draw data, and writes SVG. PDF and PNG are written by the Rust export modules (9.4). Only drawing on the screen is done by TypeScript (Section 4).

- Screen display and SVG/PDF/PNG export are produced from the same draw data, so exports look exactly as on screen.
- Text on screen is drawn from the glyph positions and outlines made by the render module. The browser's own text rendering is not used. So text on screen sits exactly where it does in exported figures.
- Text in the draw data is a list of glyph runs: per run, the font, the size, the text of the run, the glyph ids and their positions in pt, and for each glyph the range of the text it shows (its cluster). PDF ToUnicode and SVG `<text>` need the text and the ranges. Each glyph outline is included once, in font units (ADR 0010).
- The draw data also contains hit-test information (where each element is on screen), used for tooltips and for selecting elements (12.3).
- The compute worker copies decimated points out of its wasm memory into an ArrayBuffer and transfers it to the main thread. The render module copies them into its own wasm memory. TypeScript reads the draw data from the render module's memory without copying, because both are on the main thread. The main thread cannot read the compute worker's memory (ADR 0012).
- Reading without copying is only for the screen. The export modules for PDF and PNG get a copy of the draw data and the font bytes (ADR 0013).
- The [draw data format](draw-data.md) is the versioned contract between Rust and TypeScript. It also describes automatic ranges, line colors and label placement.

The screen has three layers:

| Layer | Content | Redrawn |
|---|---|---|
| Graph layer | Axes, series, and text drawn from the draw data. The result is kept as images, with the series apart from the axes and text, so that the series can be scaled and moved alone during zoom and pan (ADR 0011) | Only when the figure changes |
| Overlay layer | Cursor, crosshair, selection, highlighted points | Every frame (cheap) |
| HTML layer | Tooltips, input boxes for editing labels in place | When needed |

### 9.2 Fonts

- Measuring text exactly and embedding fonts in PDF requires the font files themselves. Browsers normally cannot read the files of fonts installed in the OS, so fonts are handled in two ways:
  - [Proposal] Bundle freely redistributable fonts with the app, such as Arimo (metric-compatible with Arial/Helvetica, from the Liberation Sans family) and Tinos (metric-compatible with Times). Both use the SIL Open Font License 1.1, and their license files are shipped with them
  - Bundle a fallback font for symbols that the main font does not have (for example, Arimo has no "∝"): Noto Sans Math (SIL Open Font License 1.1, ADR 0010). A glyph missing from the chosen font is taken from the fallback font. It is shipped as a subset of its symbol blocks and loaded the first time a label needs it. The Service Worker precaches it, so it is also there offline (ADR 0013). A label laid out before the font arrives must be laid out again. How this is done is decided in M5 (roadmap.md). [To confirm] The build-time subsetting tool (it must keep the cmap, OS/2, GSUB, GPOS, and GDEF tables) and the list of Unicode blocks in the subset
  - The user loads font files they have. [To confirm] Also consider using installed fonts through Chrome's Local Font Access API
- M2 ships [Arimo Regular](fonts.md) for plain labels and numeric ticks. Text notation and the fallback font come in M5.
- Bundled fonts are stored without TrueType hinting. figlab draws glyph outlines and does not use hinting. Without it, Arimo Regular is 36% smaller (ADR 0013).
- Bundled fonts are static fonts, not variable fonts. So PDF export does not need subsetter's `variable-fonts` feature (ADR 0010).
- Only the glyphs used are embedded in PDF (subsetting).
- The same font files are used for the screen, SVG, PDF, and PNG. Text on screen is also drawn from the glyphs produced by the render module, not by loading the font into the browser (9.1).

### 9.3 Large data

| Output | Method |
|---|---|
| Screen (lines) | Decimated to the first, minimum, maximum, and last point per pixel column (M4), computed in the compute worker. One point beyond each edge of the view is kept, so lines that cross the plot edges are drawn. A NaN in x or y breaks the line. Inside one column, the points between two breaks are drawn as one vertical line from their minimum to their maximum. Otherwise the line looks the same as without decimation. For each plotted y series, the worker builds a min/max pyramid when it is first needed (about 3 bytes per point) and drops it when the series is no longer plotted. With it, decimating 10 million points takes a few milliseconds at any zoom; data with a NaN in most blocks of the pyramid costs as much as a scan of the visible points (ADR 0011). [To confirm] Lines whose x is not ascending cannot be decimated by x column; how to draw them is open |
| Screen (markers) | Traces with more than 100,000 points are drawn with WebGL. Points are sent to the GPU once, in data coordinates. Zoom and pan happen on the GPU, so the data is not sent again on every zoom. The whole trace crosses from the compute worker to the main thread once, in chunks (ADR 0012). x is stored on the GPU as integer fixed point (two 32-bit integer words), so that the positions match f64 at any zoom; f32 values, even split into a high and a low part, are not enough (ADR 0011). A log scale on y is applied on the GPU. For a log scale on x, the worker computes log(x) in f64 and the points are sent again, because log(x) in f32 on the GPU loses small steps |
| SVG/PDF (lines) | The same decimation at the export resolution (e.g. the same as 1200 dpi) keeps file sizes small |
| SVG/PDF (markers) | A trace with many points can be embedded as a raster image on its own (`plot … raster=true`). A warning is shown on export above a certain number of points |

For a linear xy line, x and y must have the same length.
A plotted line keeps shared handles to both arrays so it can reuse its min/max pyramid across requests. Replacing either array invalidates that line and its pyramid.
The worker checks the order of x once per array. Equal x values are allowed.
The same check records whether x has missing values. If there are none, building the pyramid only needs to read y.
A block of equal y values uses the first sample for both extrema.
A missing x breaks the line in the column of the preceding x.
The M2 selector reports unsorted x to its caller. How to draw such a line remains open.

Use the plot width in device pixels for the screen.
For export, use the plot width in points times the requested dpi divided by 72, rounded up to a whole column.
Include both ends of the x range. The right end belongs to the last column.
Keep each selected sample once, in input order. Ties go to the first sample.
Within a column, select the points before the first break and after the last break separately.
Of the points between those breaks, keep only the minimum and maximum.

### 9.4 Formats

- SVG is written by the render module. PDF and PNG are written by two separate wasm modules, export-pdf and export-png. They are loaded the first time the user exports, and they take the draw data and the font bytes from the render module (ADR 0013).
- SVG: text is written as `<text>`. An option converts text to paths.
- PDF: fonts are embedded and text stays text. Colors are RGB only (no CMYK).
- PNG: drawn by the export-png module (tiny-skia) at the chosen resolution (dpi). Canvas is not used, so the browser and the command line produce the same image. An option makes the background transparent.
- Exports are produced from the graph settings (the graph model) only; the view state (12.3.1) is not used. When the view state differs from the settings, see 12.3.4.

## 10. Import

| Format | Description | Phase [Proposal] |
|---|---|---|
| CSV / TSV / text | Delimiter, header row (column names), comment prefix, lines to skip, encoding (UTF-8 / Shift_JIS, etc.), missing-value markers, and column names can be set. Anything not set is detected automatically (10.1) | MVP |
| Text with several data blocks | Several tables separated by blank lines or heading lines are imported into one folder per block | v1 |
| Paste from spreadsheet software | Imported as tab-separated text | MVP |
| .npy | The NumPy format. Since it is also the storage format, data made with other tools can be imported as is | MVP |
| Parquet | One array per column | v1 |
| HDF5 / NeXus | Read with h5wasm (HDF5 compiled to wasm) | Future |

```figc
source raw
load "scan01.csv" from=raw format=csv header=1 sep=comma comment="#" encoding=shift_jis
    names=[energy, intensity, err] into=sample1
```

- Source folders are registered with a name by `source` and referred to with `from=<name>`. Access to registered folders is stored in the browser, so commands in the history can be re-run as they are.
- A wildcard in the file name (`"scan*.csv"`) imports each matching file into its own folder, named after the file (without extension), under the `into` folder. Combined with `for d in folders(…)`, the same processing can be repeated.
- If an array with the same name already exists, it is an error. Add `replace=true` to replace it.
- Files are passed to the compute worker as `File` objects. The compute worker reads them in parts: as a stream, or in slices with `File.slice()` for formats that need random access, such as Parquet. The main thread does not read file contents (ADR 0012).
- Dropping a file imports it with the detected settings and plots it immediately (1.2). To correct the settings, open the import panel with a preview. The chosen settings are recorded in the history as the matching command.
- The note of each imported array records the source file name, its modification time, and the import settings. [To confirm] The source file itself is not copied into the project.

**Command imports (M4).** The CLI and compute worker use the same reader and name checks.
The runner accepts a quoted base name and the literal options in `commands.json`.
Without `format`, a `.npy` extension selects NumPy. Otherwise detect a delimited table.
A one-column numeric CSV can still use the M2 form below.

- `source` registers a name. The CLI checks the matching project subdirectory.
  The browser checks access to the selected folder or the single dropped file.
  Project source names must be portable and distinct even after ASCII case folding.
  An invalid registration, missing grant or refused read gives E5007. See [source resolution](replay.md#files-and-import-settings).
- `into` may name a new folder under an existing parent. The current folder stays unchanged.
  A wildcard considers regular files in that source only. No match gives E5007.
  Read every file before publishing any folder or array. A failed or cancelled command leaves earlier results intact.
  `replace=true` preserves other entries in the same folder.
- Text columns use the detected types and units. Store absolute date-time seconds and keep the first finite timestamp as the plotting origin in the note.
  Notes also include the original label, resolved settings and metadata lines.
  Quick Plot records every accepted name explicitly and records only the options the user set.
- `layout=matrix` combines columns of one type in row order. The column labels belong to x.
  Store a shared unit when all units agree. Keep all original labels and units in the note.
  A [NumPy file](npy.md) always supplies one array with its own type and dimensions.
  Use one explicit name for a matrix or NumPy array, or infer it from the file stem.

**Inferred names (M3).** When `names` is absent, use the column label for each array.
For a matrix or a folder created by a wildcard, use the file name without its last extension.
Keep the original labels and file name in the notes. Show the original label in Quick Plot when present. The notes share one copy of the metadata lines before the table.

- Keep valid local names (language.md 2.3). For `load`, check nonempty labels or file stems for duplicates (E3008) and ASCII case conflicts (E3003) before assigning names, even with `replace=true`.
- When Quick Plot chooses names, keep the first occurrence of a label. Treat later exact copies as missing names. This also applies to labels that cannot be local names. Keep the original labels on every column. For example, `x,rate,/s,rate,/s` gives `x,rate,col3,col4,col5`. Labels that differ only in ASCII case still give E3003. Explicit names must be unique.
- Use `colN` for a missing, empty, invalid, overlong or reserved label, including a command name. N is the column number starting at 1. Without a header the names are `col1`, `col2`, and so on.
- Use `fileN` for an unusable file stem. For one file N is 1. For a wildcard, number the matched files from 1 in ascending UTF-8 byte order of their file names.
- Reserve valid names first. If a generated name would collide even in ASCII case, append `_2`, `_3`, and so on until it is free. For example, `2theta,Col1,fit` gives `col1_2,Col1,col3`.
- Explicit names still follow language.md 2.3. Entries in the destination do not affect inferred names. Apply the usual checks in 5.2 before storing any arrays.

**M2 numeric CSV.** The browser and CLI pass the file name and modification time to the same reader.
Read UTF-8 with an optional BOM, comma separators, a decimal point and one header row of local names.
Each non-empty data row must have as many fields as the header. Require at least one data row.
A field can have one pair of surrounding double quotes.
Ignore empty lines, including in a one-column file. Use two quotes for an empty field on its own line.
Trim whitespace in a data field after removing its quotes. Keep header whitespace.
Invalid or overlong names give E5007. Reserved words and command names give E3004.
The note starts with the file name in double quotes after `file=`. Escape a quote or backslash with a backslash.
Keep all other characters as received. Record the modification time in milliseconds since the Unix epoch.
Accept finite numbers, `inf`, `+inf`, `-inf` and the missing values in 10.1.
Keep the column order and the positions of missing samples.
Read errors and malformed files give E5007. Name conflicts follow the rules in language.md 2.3 and 5.4.
Publish all columns together. A failed import leaves existing arrays unchanged, even with `replace=true`.

### 10.1 Automatic detection

The M3 reader in `figlab-io` detects one table in this order. The fixtures in `tests/import/` check the result.

1. Check the **encoding**. A UTF-8 byte order mark requires UTF-8. Skip the mark. Otherwise try UTF-8 first, then Shift_JIS. Do not replace invalid input with replacement characters.
2. Ignore **comment lines** wherever they occur. The first non-space character of a comment is `#`, `%` or `;`. Report the first prefix seen.
3. Find the **delimiter and table start**. Try tab, semicolon, comma and whitespace in that order. For each candidate, find the longest run of rows at the end of the file with the same field count of two or more. Ignore blank lines between rows. Prefer runs with at least one non-whitespace character over runs of tabs and spaces alone. Then take the longest run. Break ties in the order above.
   - If whitespace wins but a tab, semicolon or comma run of at least two rows keeps a valid `YYYY-MM-DD HH:MM:SS` field intact, take the best of those runs. This avoids splitting a timestamp after a two-word metadata line. An explicit delimiter always wins.
   - In whitespace mode, split on runs of spaces and tabs. Ignore leading and trailing spaces and tabs.
   - In tab mode, keep a line of tabs as a row of missing samples. Ignore a line of whitespace only if it contains no delimiter.
   - A quoted field may contain delimiters. A pair of double quotes inside it stands for one double quote. Each record fits on one line.
4. Keep the **metadata lines** before the first table row for the array note, including blank lines but excluding comments. Their number is `skip`. A change in row width can hide earlier measurements. Check the skipped lines with the chosen delimiter.
   - If a row with at least two fields is followed by another such row with only numbers or missing values, report E5007. Also report E5007 for a malformed quote after a delimiter on that second row.
   - Check the last non-blank skipped row. If the rows on either side both have the table width, reject a malformed quote in any field of the skipped row. Also reject it if both neighbors have a number or a date-time. These errors give E5007.
5. Select a **decimal comma** only when the delimiter is not a comma, digits surround at least one comma and digits surround no point. Otherwise use a decimal point.
6. Choose the most frequent **column type** (number, date-time or string) per column. Leave out the first two rows and missing values. For a table with only one or two rows, use the last row. A tie gives a string column. An empty vote gives a numeric column.
7. Check the **header and unit rows**. The first row is a header if any field does not fit its column type. Only then check the second row for units by the same rule. Always keep at least one data row.
8. Treat empty fields, `NaN`, `nan`, `NA`, `N/A` and `-` as **missing values**. They fit every type.

Date-times use `YYYY-MM-DDTHH:MM:SS` or `YYYY-MM-DD HH:MM:SS` with a valid calendar date and a 24-hour clock.
The date and time must share one field. In whitespace mode, quote a date-time that contains a space.
An unquoted space in that mode separates two fields.
Store seconds since `1970-01-01T00:00:00` without applying a local time zone.
Keep each missing sample in place. Use NaN for numbers and date-times and an absent value for text.
Keep the original label, unit and text fields. Trim surrounding whitespace when checking numbers, date-times and missing markers.
Fail with E5007 if the encoding is invalid, no table is found or a data value does not fit its detected type.
Before allocating columns, estimate the memory for the input, decoded and copied text, metadata, type counts, headers and samples.
Use the same estimate on native and wasm. Return E5007 if it exceeds the 2 GB budget (Section 13) or a buffer cannot be reserved.
Return the columns together only after the last row passes.

**Import overrides.** When the user corrects a setting, read the whole file again. Detect each omitted setting. Explicit settings use the general reader with a contiguous input buffer, even for numeric CSV. It uses the same memory budget as automatic import.
Use the values of the `load` options in `spec/commands.json`.

- Use the chosen `encoding` without replacement characters. Reject Shift_JIS if the file has a UTF-8 byte order mark.
- Use `comment` as the only prefix after leading whitespace. In the panel, ignore leading whitespace in the prefix too. An empty prefix disables comments.
- The browser accepts `skip` from 0 to 4,294,967,295 at the wasm boundary. Count exactly `skip` metadata lines after removing comments. Include blank lines in this count. Require a consistent width for the remaining table rows.
- Use the chosen `sep` and `decimal`. A decimal comma rules out a comma delimiter.
- Keep exactly `header` rows for labels and units. Use every remaining data row to choose column types. Require at least one data row.
- The `missing` list replaces the default markers. Empty fields are always missing, even with an empty list.
- Use one valid local name per column when `names` is supplied. Check for duplicates and ASCII case conflicts. Keep the source labels.

**Incremental numeric CSV.** The reader can process a UTF-8 file with an unquoted comma-separated header and numeric rows in one pass.
Use this path only when the result agrees with full detection, including missing samples.
Keep the output columns and at most 64 KiB of one unfinished record between chunks.
Decode a record after joining its bytes, even if a chunk ends inside a character or between CR and LF.
Read a final record without a newline. Check the total byte count before returning the table.
For an ambiguous header, another format, a longer record or a late mismatch, discard the unpublished columns and run full detection on the entire file.
Cancelling an import also discards the unpublished columns.

- The result of detection is shown on one line in the Quick Plot panel (e.g. `UTF-8 · comma-separated · 12 metadata lines skipped · header row · unit row`).
- Detection is tested with files actually produced by measurement instruments.
- For files over 1 MiB, the browser requests a separate preview of complete lines within the first 256 KiB. Draw it before the full read if those lines form a plottable table. Skip the preview when the prefix is ambiguous or incomplete. The preview can differ from the final graph.
- Reject files over 500,000,000 bytes before allocating the input. The worker estimate counts at least four bytes per input byte against the 2 GB budget. Read in 1 MiB chunks. Feed numeric CSV to the incremental reader. If it requests full detection, discard its columns and read the file again with the general reader. Other formats can still need a contiguous copy.
- A preview never changes the saved graph. Allow cancellation between chunks and before committing graph operations. On cancellation or a late error, discard the new data and keep the previous plot. Enable export only after the import ends.

## 11. Project storage format

### 11.1 Layout

The same idea as Excel files (.xlsx), which are zip files of XML and other files. Everything inside is in formats that other tools and AI can read directly.

```
myproject.figlab/
├── manifest.json        format version, app version, created/modified times
├── data/                mirrors the folder hierarchy (data/ corresponds to root)
│   └── sample1/
│       ├── _folder.json   variables in the folder, ordering
│       ├── energy.npy     numeric data (NumPy format)
│       ├── energy.json    coordinates, units, dimension labels, note
│       ├── labels.json    string arrays are stored as JSON arrays
│       ├── labels.meta.json   metadata for the string array
│       └── ...
├── graphs/fig1.json     graph model (8.1)
├── pages/page1.json     pages (8.6)
├── styles/paper.json    style templates (8.7)
├── sources.json         names of folders registered with source
├── procedures/*.figf    user functions (6.4)
└── history.figc         command history (appended in the canonical format)
```

- Numeric data is stored as `.npy` (the standard NumPy format). It has its type and shape as text at the start and can be read by many tools. Unlike CSV, values lose no precision, and size stays reasonable even at the 10 GB scale.
- Graphs and metadata are JSON. User functions and the history are plain text. So diffs can be viewed with jj/git.
- The history `history.figc` is a command file that can be re-run as is with `figlab run`.

### 11.2 Folder and zip [To confirm]

See [folder format 1](project.md) for the manifest, sidecars, validation and recovery rules.

This document reads the draft's Decision 4 ("something like the Excel file format") as follows:

- **While working, the project is a folder.** Saving rewrites only the files that changed, so saving finishes quickly even for a 10 GB project.
- **To bundle the project into a single file, the same contents are exported as an uncompressed zip, `.figz`** (for sharing and archiving). Opening a `.figz` extracts it into a folder to work on.

Always working on a single zip file would mean rewriting the whole file on every save for a 10 GB project, which is impractical.

### 11.3 Saving

- Saving is explicit (⌘S). Only changed arrays and graphs are written.
- The compute worker writes arrays to the file itself, in chunks. It gets the file or folder handle from the main thread, so array contents do not cross to the main thread (ADR 0012). [To confirm] Writing from the worker, with `createWritable()` or an OPFS sync access handle, is not tested yet.
- [Proposal] v1: unsaved changes are kept temporarily in browser storage (OPFS) for crash recovery.
- The format version is stored in `manifest.json`, and projects in older versions are converted automatically when opened.

## 12. User interface

The user works with several windows side by side, implemented as dockable panels within a single browser page.

- Quick Plot panel (12.2)
- Data browser: a tree of folders and arrays. Arrays can be dragged into graphs and tables
- Command line and history (12.1)
- Tables (several can be open)
- Graphs and pages (several can be open)
- Property panel: settings of the selected element (trace, axis, text, etc.). Also opened by double-clicking an element on a graph
- Fit dialog (6.5)
- Editor: edits user functions (`.figf`) and scripts (`.figc`) (12.1)
- Help panel (6.8)

Operations on graphs are described in 12.3.

### 12.1 Command line and editor

See [Using the Commands panel](editor.md) for keyboard controls, script execution and project saves.

The command line and the editor use the same editor component (CodeMirror 6) and the same language service. They share these features:

| Feature | Description | Phase [Proposal] |
|---|---|---|
| Highlighting | Colors keywords, command names, option names, numbers, lengths (`60mm`), colors, strings, and comments. The keyword lists are generated from `commands.json` | MVP |
| Completion | Offers candidates depending on the position (table below) | MVP |
| Hover help | Hovering a name shows the same content as `help` (6.8) in a small popup. For fit models: the formula and the meaning and unit of each parameter | MVP |
| Diagnostics | Underlines problems while typing, with the same error codes and messages as `figlab check`. Syntax errors are detected immediately; name and type errors are detected against the contents of the project | MVP |
| Signature help | Typing `(` after a function shows its arguments and highlights the current one | v1 |
| Formatting | Formats to the same canonical format as `figlab fmt`, on save or by shortcut | v1 |
| Go to definition / rename | Jumps to the definition of a user function. Renames arrays and functions across the project | v1 |

Completion candidates:

| Position | Candidates |
|---|---|
| Start of a statement | Command names, `let` / `array` / `for` |
| After a command | Options of that command (excluding those already used) |
| After `style=` and similar | Allowed values (`markers`, `line`, etc.) |
| Where an array is expected | Arrays in the current folder. After `root.` or `d.` (a loop variable), the contents of that folder |
| After `model=` | Built-in models and user functions with `\|` |
| Inside `init=(` or `fix=[` | Parameter names of the model |
| Where a function is expected | Built-in functions and user functions (with their signatures) |
| Where a length is expected | Units (`mm`, `pt`, etc.) |

Command-line specific behavior:

- Enter runs the statement. If the statement is incomplete (inside a `for`, unclosed parentheses), it is not run; a new line is started with automatic indentation. Shift+Enter always inserts a new line.
- ↑↓ move through the history, which can also be searched.
- GUI operations are also shown in the history as matching commands.
- A button stops a running `for`.

Editor-specific behavior:

- User functions (`.figf`) and scripts (`.figc`) can be opened in tabs.
- A script can be run for the selected range only, or as a whole file.
- Saving a user function file checks its syntax; if there are no problems, the functions can be used immediately.

### 12.2 Quick Plot panel

Opens when a file is dropped and gathers the Quick Plot operations (1.2).

- Shows the result of import detection on one line. The **Edit import settings** button opens the import panel with a preview.
- Keep the file available to correct settings even when the first import fails, unless it exceeds the 500,000,000-byte limit. Show up to five rows and eight columns. Read complete lines from the first 256 KiB or the whole file if it fits. The sample can differ from the full table. Allow reimport even when the sample alone cannot be parsed.
- Use the same parser for the sample and the full file. Leave fields blank for automatic detection. A change updates the sample only. **Reimport file** applies the settings to the whole file and resets the column selection on success. Keep the last good plot and settings on failure.
- In the list of columns, select one column as x and check the columns to plot as y.
  - Choose the first numeric or date-time column that leaves at least one other numeric column for y. Skip columns with no finite samples. Plot all remaining numeric columns if there are six or fewer. With seven or more, plot only the first. Keep the file order, including constant columns.
  - For lines, x must be ascending (9.3). Show date-time values in the panel. Show calendar labels by default for a date-time x. **X-axis labels** switches between **Date and time** and **Elapsed seconds**. Keep the choice when toggling y series. Reset it on an x change. Both modes use seconds from the first valid timestamp. Keep the original samples in the worker.
  - Selecting a new x removes it from y. If this would leave no y series, use the old x if numeric, or the first available numeric column. Keep at least one y selected.
  - The panel and table show source labels and units. If a local name differs from the label, show it first so repeated labels can be distinguished. Use the same heading for the column controls, Quick Fit and tooltips. Use local array names on the axes and `value` for a shared y axis. Match each selected column to its line color (8.1).
  - Check the memory estimate for column names, notes and summaries before building them. Report E5007 if the table and its summaries exceed the budget in Section 13.
  - On a new file or column change, prepare all graph operations before replacing the displayed plot. If any step fails, keep the previous plot, selection and SVG available.
  - Selecting a text X gives a category axis (8.3.1). Choose **Grouped bars**, **Stacked bars** or **Category counts**.
    When a line cannot be drawn on drop, try the first text column. Use counts if there is no numeric Y or if the default bars would exceed 100,000.
    If there is only one usable numeric column and no other X, draw its histogram.
  - For a numeric X, choose **Histogram** under **Chart type**. Enter a bin count from 1 to 100,000 and choose **Update**.
    The default is 50. Changing from a bar chart to a numeric X selects a histogram. Choose **Lines** to plot the other columns against it.
    After a rejected drop with unsorted X, **Plot histogram** reopens the file using the first numeric column.
- Show the range, total rows and missing count. Include infinities in the range and display them as `inf` or `-inf`. Count only missing samples as missing.
- The Quick Fit section (6.5.1) shows the series to fit, the model selection, and the parameter table.
- The **Prepare figure** button names the graph, applies a template (8.7) and size, and turns it into a regular graph.

### 12.3 Operations on graphs

| Operation | How |
|---|---|
| Zoom | Drag to select a range. The wheel (pinch on a trackpad) zooms in and out around the mouse position |
| Pan | Drag while holding Space |
| Reset | Double-click to return to the range in the graph settings |
| Toggle log scale | `L` key on the axis under the mouse |
| Read values | Hover over the data (12.3.2) |
| Show/hide series | Click the legend (12.3.3) |
| Quick Fit range | Drag while holding `F` (6.5.1) |
| Move legends and annotations | Drag. Recorded as a command on release |
| Edit labels | Double-click to edit in place |

- While zooming or panning, TypeScript scales and moves the current image of the series, so the screen responds at once. Axes and text are not scaled. At the same time, it asks the compute worker for the points of the current view, with at most one request in flight. Each reply goes through the render module (layout and draw data, Section 4), which also recomputes the ticks, and replaces the image. A reply that arrives after the view has moved on is shown moved to the current view. So the exact figure appears one reply after the movement stops, without detecting the end of the movement (ADR 0011). Series drawn with WebGL are transformed on the GPU.
- Ticks and tick labels update with each reply, so they lag slightly behind the image while zooming.
- For lines on linear or log axes, the screen request lists the active x and y array pairs in drawing order. It can give an inclusive x range in plot coordinates, including elapsed seconds for date-time data or base-ten exponents for log X. Both limits must be finite and the lower limit must be smaller. An invalid range gives E5007.
- Keep one min/max pyramid per active pair (9.3). Reuse it across pans, zooms and resets. On each screen request, release pyramids for pairs that are no longer active or whose arrays have changed. An export uses its own range and resolution and leaves the active set unchanged.

In Quick Plot the **Reset view** button and a double-click restore the saved ranges.
Use automatic ranges if none are saved or if the current scales differ from the saved scales.
With fixed ranges, **Auto range** fits the visible data again.
They keep the current scales and the hidden series. Choosing new columns or a new file resets the view.
The **Log X** and **Log Y** buttons do the same as pressing L over the corresponding axis.
Changing a scale resets both ranges to the limits for those scales. A log axis uses base ten. A value at or below zero breaks the line.
If all series are visible and a log scale has no usable pair, report the problem and return to linear scales.
If any series is hidden and no valid pair remains, keep the scales and draw empty axes. Use the explicit range or a default of 0 to 1 in plot coordinates (1 to 10 on a log axis).
A calendar axis stays linear. Choose elapsed seconds to use log X.
Scale changes in Quick Plot are temporary. The default SVG uses the graph settings.

#### 12.3.1 View state

The zoom range, temporary Quick Plot scales and temporarily hidden series are kept as the "view state", separate from the graph settings (the graph model).

- The view state is not recorded in the history and is not subject to Undo. It is not saved in the project either (reopening shows the graph as defined by its settings).
- Export and `figlab run` use only the graph settings (9.4).
- To apply the view state to the figure, it is committed to the graph settings (12.3.4).

#### 12.3.2 Tooltips

When the cursor comes near a data point (within 8 px by default), a tooltip shows its value. The point is also highlighted in the overlay layer.

```
norm
x = 1.9840 meV
y = 5412 counts
point 238
```

| Series type | Content |
|---|---|
| xy | Series name, x, y (with units), point index. ± values if there are error bars |
| Bars on a category axis | Series name, category name, value |
| Heatmap | x, y, and z values (with units) |
| Fit curve | Model name, x, model value |

- **Shows original data values.** The screen shows decimated points. So the compute worker finds the original point nearest to the cursor. If x is in ascending order, it uses binary search. Otherwise it uses a spatial index.
- **Digits**: enough digits to tell the original values apart (up to 6 significant digits).
- **Two hover modes** (like plotly's hovermode), switched from the graph toolbar or with the `H` key:
  - Closest point (default): the single point nearest to the cursor
  - Unified by x: one tooltip lists all visible series at the cursor's x. For each series, it uses the point with the nearest x
- When the cursor is not near a point, the cursor position (x, y) is shown in a corner of the graph. A crosshair can be shown optionally.
- **Pinning**: clicking pins the tooltip in place (several can be pinned). `Esc` clears them. Pinned tooltips are part of the view state and are not part of the figure. In v1, a pinned tooltip can be converted into an annotation (a tag, 8.5) to keep it in the figure.
- **Copy**: pressing ⌘C while a tooltip is shown copies the values as tab-separated text.
- Hidden series (12.3.3) are excluded.
- In Quick Plot, search the visible part of the original ascending X array. Use CSS pixels for distances. The closest point must be within 8 pixels. Unified mode needs a visible sample within 8 horizontal pixels. Then find the nearest visible X in each series. Skip missing samples and nonpositive values on log axes.
- Number samples from zero. For date-time columns, keep the original timestamp when copying a point. In elapsed mode, show seconds and the original timestamp together. Changing the plot or its view clears pinned points. Invalid hover geometry gives E5007.
- A fitted line uses the model samples drawn for the curve. Show the model name, X and Y. Omit the row number. Prefer a data sample in a tie. Skip initial-value previews.
- For a bar, measure the distance to its visible rectangle. Unified mode shows the same row across visible series.
  Report the component value on a stack and the bin center on a histogram. Copy category names in place of numeric X.
- In unified mode, search within the trigger radius until one series has a hit. Then also find the nearest visible sample in each other series, including those checked earlier. Only a full search can prove an entire trace lies outside the view. Reuse that result for the same bounds, scales and time origin until the next screen request.
- On a linear Y axis, a signal can cross the view without a single visible sample. Before its first hit, the unified search can skip a block of 16 leaves if all its Y values fall outside the closed interval. This also works for blocks with missing values.

#### 12.3.3 Showing and hiding series

As in plotly, clicking the legend shows or hides series temporarily.

| Action | Result |
|---|---|
| Click a legend entry | Toggles that series. Hidden entries are shown dimmed in the legend |
| Double-click a legend entry | Shows only that series. Double-clicking again shows all series. Shift+Enter on a focused entry does the same |

- When an axis range is automatic, it is recomputed from the visible series only (as in plotly).
- Temporary toggles are part of the view state (12.3.1), so they are not recorded in the history and are not used for export.
- To keep a series in the graph but never draw it, set `visible=false` in the graph settings (8.2).
- This is different from the y-column checkboxes in the Quick Plot panel (12.2). The checkboxes add series to or remove them from the graph and are recorded as commands.

#### 12.3.4 View state and export

When exporting while the view state differs from the graph settings (zoomed in, series temporarily hidden), a dialog asks how to export:

- **Export as shown**: commits the view state to the graph settings in one `axis … both` command, then exports.
- **Export as defined**: ignores the view state and exports according to the graph settings.

In M3, apply the ranges, scales and visibility together with one reversible graph replacement.
Store both ranges as `auto` or both as finite increasing pairs in plot coordinates.
Log ranges use base-ten exponents. Calendar ranges use seconds from the time origin.
Category charts keep automatic ranges and a linear X mapping. The figure can keep log Y and hidden series.
When no visible positive value remains, keep the category labels and leave the plot empty.
A histogram can keep numeric ranges and log settings on both axes.
Keep hidden traces in the graph with `visible=false`. A missing flag means visible.
An export selects visible traces again at SVG resolution. It leaves out tooltips and selection handles.
Cancel leaves the figure unchanged. Skip the dialog when the view matches the settings.
Recording and replaying the commands are part of M4.

Either way, the exported figure can be reproduced from the history and the graph settings alone, and matches the result of `figlab run`. Separately from export, the graph toolbar has a button that commits the view state (**Apply view to figure**).

## 13. Non-functional requirements

| Item | Requirement |
|---|---|
| Supported browsers | All features including saving: the latest desktop Chrome / Edge. Quick Plot (1.2) and export also work in the latest Safari / Firefox |
| Startup | Usable within 2 seconds of opening the page (from the second visit, with the cache in effect). "Usable" means that the UI is painted, the three startup wasm modules are instantiated, and the compute worker and the language service worker have each answered a first request. The bundled font is not part of it. The download has size budgets per module and in total, checked in CI (ADR 0013) |
| Offline | After the first visit, works without a network (Service Worker caches the whole app). Never sends data anywhere |
| Distribution | GitHub Pages. No special HTTP headers are required. The command-line tool `figlab` is distributed as binaries on GitHub Releases |
| Memory | Arrays held in memory during work are kept to about 2 GB in total; unchanged arrays not in use are unloaded first. The limit is on the compute worker's wasm memory, plus the ArrayBuffers in flight outside it. wasm memory never shrinks; pages freed by one array are reused by later arrays (ADR 0012). Raising this limit with 64-bit wasm (memory64) may be considered in the future |
| Quick Plot speed | [Proposal] A 100,000-row CSV is plotted within 1 second of being dropped. A 100 MB CSV starts plotting while still being read, with the first drawing within 2 seconds. Re-plotting after switching columns within 0.2 seconds. Quick Fit gives results within 0.2 seconds for ranges of up to 100,000 points. While the range is being dragged, the fit runs again when the movement stops |
| Interaction | [Proposal] Zoom and pan respond at 60 frames per second. The exact figure replaces the temporary one within 50 ms after movement stops. Tooltips appear within 16 ms of cursor movement (except the first time for large series whose x is not ascending, when the index is built). Toggling series from the legend and redrawing after a style change within 50 ms |
| Performance targets | [Proposal] Redrawing a 10-million-point trace within 0.2 seconds (once decimated), re-decimation on zoom within 0.5 seconds, arithmetic between two 10-million-point arrays in about 0.1 seconds, smooth table scrolling. The time to import a 10-million-row CSV is set after measurement |
| Reproducibility | The same project and the same commands give bit-identical results in the browser and on the command line |
| Undo/Redo | [Proposal] Operations on graphs, pages, and styles can be undone without limit. Data changes can be undone only when the array before the change is below a certain size (e.g. 100 MB) |
| UI language | English only. Menus, buttons, dialogs, error messages, warnings, help, completion descriptions, and the output of the `figlab` command are all in English. There is no localization mechanism (no translation files). User-written content (labels, `///` comments, strings other than names) may be in Japanese or any other language |
| License | MIT OR Apache-2.0. Users may choose either. Dependencies and bundled fonts must use licenses that are compatible with both (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode, OFL for fonts, and similar). GPL and other copyleft licenses are not allowed. This is checked in CI (development.md 5.2) |

## 14. Phases [Proposal]

The draft's requirements have no priorities yet, so this document proposes them.

### MVP

- **Quick Plot**: plot on drop with automatic detection; the Quick Plot panel; zoom, pan, and log toggle; tooltips; showing and hiding series from the legend; Quick Fit (built-in models, automatic initial values, range selection, parameter display and copy); Quick Plot in Safari and Firefox
- **Publication figures**: publication-ready default style; style templates; physical sizes; text formatting; legends; SVG/PDF/PNG export
- **Data**: folders and arrays (1D/2D, coordinates); CSV/TSV/text/.npy import; tables (viewing, light edits, paste); saving and resuming in folder format
- **Plots**: xy traces (lines, markers, per-point overrides, error bars); histograms; bar charts on category axes and `count`; heatmaps and color bars; left, right, bottom, and top axes (linear, time, log, category)
- **Command language**: definitions, assignments, commands, built-in functions, user functions; the command line and history; the editor and language service (highlighting, completion, hover help, diagnostics); `figlab check`, `figlab fmt`, `figlab run`

### v1

- `for` (its grammar is fixed in the MVP)
- More language service features (signature help, formatting, go to definition, rename) and `figlab lsp`
- All features of the `fit` command (user-function models, fixed parameters, bounds, weights, the fit dialog; 6.5)
- Fills, value-dependent color and size, offsets and scale factors
- Extra axes
- Annotations (including turning pinned tooltips into annotations), pages (multi-panel figures), insets
- Per-category aggregation (`groupmean`, etc.)
- Import of text with several data blocks, Parquet, `.figz`
- More Undo support, crash recovery

### Future

- Contours, waterfalls, box plots, math typesetting
- HDF5/NeXus import, display of 3D and higher arrays
- Global fits, confidence bands, Quick Fit with several peaks and linear backgrounds

- MVP completion is judged against the acceptance figures (`tests/figures/`) and the Quick Plot speed targets (Section 13).
- In the MVP, everything from Quick Plot to export can be done in the GUI alone, without writing commands (1.2).
- For the command language, language.md, `commands.json`, and the conformance tests are fixed at the very start of the MVP, before implementation.

## 15. Open questions

| # | Question | Current answer |
|---|---|---|
| 1 | Storage format: is this reading right? "Work in a folder. To make one file, export a zip." | As in 11.2 |
| 2 | Does "10 GB per project" mean the total on disk? What is the upper limit on data drawn at once in one graph? | Total on disk. Up to 2 GB in memory at once |
| 3 | Was "3D surface plots" removed from the non-goals because they are planned? | Not included in the phases either |
| 4 | Open questions about the command language | Decided. See language.md Section 11 |
| 5 | Should source files be copied into the project (Section 10)? | No |
| 6 | Which fonts can be used (9.2)? | Bundled fonts + fonts loaded by the user |
| 7 | Acceptance figures and priorities of each requirement (draft) | The proposal in Section 14 |
| 8 | How do file names and column labels become local names? What if there is no header? | Section 10, inferred names ([#81](https://github.com/maisal/figlab/issues/81)). Keep valid names and use numbered names for the rest. |
