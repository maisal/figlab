import { tableCommands } from "./table-edit";
import { UndoData, undoLimit } from "./undo-worker";
import { maxRows, maxColumns, type TableArray } from "./table-data";
import { runImport } from "./imports";
import { Sources } from "./source";
import type { FitResult } from "./fit";
import type { Hit } from "./hover";
import { maxFileSize } from "./messages";
import init, {
  type CsvInput,
  FunctionFiles,
  FunctionSession,
} from "../wasm/compute.js";
import type { FunctionEntry, NameIndex } from "./language-messages";
import { ProjectSession, type PlotSamples } from "./project";
import * as quick from "../wasm/compute.js";
import {
  initialSelection,
  categorySelection,
  lineColumns,
  type Selection,
  type Column,
} from "./selection";
import type { Graph, GraphOperation } from "./graph";
import type {
  Overrides,
  Applied,
  MainMessage,
  Request,
  WorkerMessage,
} from "./messages";

// Start the download with the worker. Report a load failure on the first drop.
const startup = init().catch(
  (error: unknown) => new Error("Cannot load compute wasm", { cause: error }),
);

type Table = {
  samples: PlotSamples;
  columns: Column[];
  summary: string;
  name: string;
};
let table: Table | undefined;
let project: ProjectSession | undefined;
let functions: FunctionSession | undefined;
let procedures: Map<string, Uint8Array> | undefined;
let active: number | undefined;
let cancelled = false;
const undo = new UndoData();

function checkCancelled() {
  if (cancelled) throw new Error("Import cancelled");
}
let reply: ((message: Applied) => void) | undefined;

function send(message: WorkerMessage) {
  const transfer =
    "points" in message
      ? [message.points]
      : "cells" in message
        ? [message.cells]
        : [];
  globalThis.postMessage(message, { transfer });
}

const CHUNK = 1024 * 1024;

function workBudget() {
  return Math.max(
    0,
    (functions?.procedure_budget() ?? 2_000_000_000) - undo.retained,
  );
}

// Keep the current plot until its replacement succeeds. The runner
// already reserves the active command arrays and procedure snapshot.
function importBudget(): number {
  return Math.max(0, workBudget() - (table?.samples.stored_bytes() ?? 0));
}

async function incremental(
  file: File,
  budget: number,
  { CsvStream }: typeof quick,
  snapshot?: Blob[],
) {
  const reader = new CsvStream(file.size, budget);
  try {
    for (let start = 0; start < file.size; start += CHUNK) {
      const bytes = await file.slice(start, start + CHUNK).arrayBuffer();
      checkCancelled();
      snapshot?.push(new Blob([bytes]));
      if (!reader.push(new Uint8Array(bytes))) {
        reader.free();
        return undefined;
      }
    }
  } catch (error) {
    reader.free();
    throw error;
  }
  return reader;
}

const SAMPLE = 256 * 1024;

async function read(
  file: File,
  preview = false,
  overrides?: Overrides,
  snapshot?: Blob[],
  backend = quick,
) {
  const module = backend === quick ? await startup : await backend.default();
  const { CsvInput } = backend;
  if (module instanceof Error) throw module;
  const { memory } = module;
  let input: CsvInput | undefined;
  try {
    const budget = importBudget();
    // The full reader reserves three input lengths for decoded text.
    const inputSize = preview ? Math.min(file.size, SAMPLE) : file.size;
    if (file.size > maxFileSize || inputSize > budget / 4)
      throw new Error("table exceeds the import memory budget");
    if (preview && file.size > SAMPLE) {
      // Never guess at the encoding of a partial line or split character.
      const first = new Uint8Array(await file.slice(0, SAMPLE).arrayBuffer());
      checkCancelled();
      const end = first.lastIndexOf(10) + 1;
      if (!end) throw new Error("No complete rows in the preview");
      input = new CsvInput(end, budget);
      new Uint8Array(memory.buffer, input.address(), end).set(
        first.subarray(0, end),
      );
    } else {
      if (!overrides && file.size > CHUNK) {
        const reader = await incremental(file, budget, backend, snapshot);
        const result = reader?.finish(file.name, BigInt(file.lastModified));
        if (result) return result;
        if (snapshot) snapshot.length = 0;
      }
      // Another format, or a late ambiguity. Full detection sees the entire file.
      input = new CsvInput(file.size, budget);
      const address = input.address();
      for (let start = 0; start < file.size; start += CHUNK) {
        const bytes = await file.slice(start, start + CHUNK).arrayBuffer();
        checkCancelled();
        snapshot?.push(new Blob([bytes]));
        new Uint8Array(memory.buffer, address + start, bytes.byteLength).set(
          new Uint8Array(bytes),
        );
      }
    }
  } catch (error) {
    input?.free();
    checkCancelled();
    const reason =
      error instanceof Error && error.message
        ? error.message
        : "cannot read CSV data";
    if (/^E\d{4}: /.test(reason)) throw error;
    throw new Error(`E5007: cannot read or write '${file.name}': ${reason}`, {
      cause: error,
    });
  }
  // finish consumes the allocation even if the parser rejects the file.
  if (overrides)
    return input.finish_with(
      file.name,
      BigInt(file.lastModified),
      JSON.stringify(overrides),
    );
  return input.finish(file.name, BigInt(file.lastModified));
}

function apply(id: number, step: number, json: string) {
  const operation = JSON.parse(json) as GraphOperation;
  return new Promise<void>((resolve, reject) => {
    reply = (message) => {
      if (message.id !== id || message.step !== step) return;
      reply = undefined;
      if (message.error !== undefined) reject(new Error(message.error));
      else resolve();
    };
    send({ kind: "apply", id, step, operation });
  });
}

type Settings = {
  encoding: "shift_jis" | "utf8";
  sep: "tab" | "whitespace" | "semicolon" | "comma";
  skip: number;
  header: number;
  decimal: "point" | "comma";
  comment: string | null;
};

function describe(samples: PlotSamples, name: string): Table {
  const { columns, settings: s } = JSON.parse(samples.summary()) as {
    columns: Column[];
    settings: Settings;
  };
  const parts = [
    s.encoding === "utf8" ? "UTF-8" : "Shift_JIS",
    s.sep === "whitespace" ? "whitespace" : s.sep + "-separated",
  ];
  if (s.skip)
    parts.push(
      String(s.skip) +
        " metadata " +
        (s.skip === 1 ? "line" : "lines") +
        " skipped",
    );
  parts.push(["no header", "header", "header and units"][s.header] ?? "");
  if (s.comment) parts.push(s.comment + " comments");
  if (s.decimal === "comma") parts.push("decimal comma");
  for (const column of columns) formatExtremes(column);
  return { samples, name, columns, summary: parts.join(" · ") };
}

// Preserve import order and source labels for the displayed table. Never
// confuse a local name with an identically named array in another folder.
function tableIndex(
  samples: import("../wasm/projects.js").Samples,
  source: Table,
  refresh = false,
) {
  const arrays = JSON.parse(
    samples.table_arrays(refresh, workBudget()),
  ) as TableArray[];
  const byName = new Map(
    arrays
      .filter((a) => a.displayed && a.width === undefined)
      .map((a) => [a.path.slice(a.path.lastIndexOf(".") + 1), a]),
  );
  const first = new Set<TableArray>();
  const columns = source.columns.map((column) => {
    const item = byName.get(column.name);
    if (!item) return column;
    item.name = column.name;
    item.label = column.label;
    item.unit ??= column.unit;
    first.add(item);
    return refresh ? { ...column, ...item, origin: item.origin } : column;
  });
  if (refresh) {
    for (const column of columns) formatExtremes(column);
    source.columns = columns;
  }
  return [...first, ...arrays.filter((a) => !first.has(a))];
}

function formatExtremes(column: Column) {
  if (column.type !== "datetime") return;
  for (const key of ["min", "max"] as const) {
    const value = column[key];
    if (
      typeof value === "number" &&
      Number.isFinite(new Date(value * 1000).getTime())
    )
      column[key] = new Date(value * 1000)
        .toISOString()
        .slice(0, 19)
        .replace("T", " ");
  }
}

function firstPlot(source: Table, histogram?: boolean): Selection | null {
  if (histogram) {
    const x = lineColumns(source.columns).y.values().next().value;
    if (x) return { x, y: [], bars: "histogram", bins: 50 };
    throw new Error("A histogram needs a numeric column");
  }
  const selection = initialSelection(source.columns);
  // Unordered numeric X cannot form a line. A table such as material,
  // as_grown, annealed can still use its text X.
  if (
    selection &&
    !selection.bars &&
    source.columns.some((c) => c.type === "string") &&
    !source.samples.ascending(selection.x)
  )
    return categorySelection(source.columns) ?? selection;
  return selection;
}

async function plot(
  id: number,
  source: Table,
  selection: Selection | null,
  preview = false,
  commit?: () => void,
) {
  if (!selection)
    throw new Error(
      `E5007: cannot read or write '${source.name}': choose a numeric pair or a text category`,
    );
  const { x, y } = selection;
  const choices = lineColumns(source.columns);
  const category = choices.categories.has(x);
  const histogram = selection.bars === "histogram";
  const count = selection.bars === "count";
  const aggregate = histogram || count;
  const validX = histogram
    ? choices.y.has(x)
    : selection.bars
      ? category
      : choices.x.has(x);
  if (
    !validX ||
    aggregate !== (y.length === 0) ||
    y.some((key) => key === x || !choices.y.has(key)) ||
    new Set(y).size !== y.length
  )
    throw new Error("Invalid column selection");
  const { samples, columns, summary } = source;
  checkCancelled();
  if (selection.bars) {
    // A preview or replacement also retains the previous table until commit.
    const pending = samples.prepare_bars(
      JSON.stringify(selection),
      source === table ? workBudget() : importBudget(),
    );
    try {
      for (const [step, operation] of pending.operations().entries()) {
        checkCancelled();
        await apply(id, step, operation);
      }
      checkCancelled();
    } catch (error) {
      pending.free();
      throw error;
    }
    samples.set_bars(pending);
  } else {
    await apply(
      id,
      0,
      samples.create_graph(x, y.length > 1, selection.elapsed ?? false),
    );
    for (const [index, name] of y.entries()) {
      checkCancelled();
      await apply(id, index + 1, samples.add_trace(x, name, index));
    }
    checkCancelled();
    samples.set_bars();
  }
  if (preview) {
    const paths = (aggregate ? [x] : y).map((name) => [
      "root." + x,
      "root." + name,
    ]);
    const counts = new Uint32Array(paths.length);
    const { buffer } = samples.points(JSON.stringify(paths), counts, 960);
    if (!(buffer instanceof ArrayBuffer))
      throw new Error("Expected a transferable buffer");
    send({
      kind: "preview",
      id,
      rows: columns[0]?.count ?? 0,
      points: buffer,
      counts: [...counts],
    });
  } else {
    commit?.();
    send({ kind: "opened", id, info: { columns, summary, selection } });
  }
}

async function prepareProject(
  project: ProjectSession,
  table: Table,
  graph?: Graph,
) {
  if (project.input) {
    const { file, overrides } = project.input;
    const backend = await import("../wasm/projects.js");
    const next = await read(file, false, overrides, undefined, backend);
    if (!(next instanceof backend.Samples))
      throw new Error("Cannot prepare project");
    try {
      next.register_drop();
      project.prepare(next, graph, importBudget());
    } catch (error) {
      next.free();
      throw error;
    }
    table.samples.free();
    table.samples = next;
  }
}
async function installProcedures(active: ProjectSession, target: Table) {
  if (!procedures) return;
  const backend = await import("../wasm/projects.js");
  if (!(target.samples instanceof backend.Samples))
    throw new Error("Project is not ready");
  const files = new backend.FunctionFiles();
  for (const [name, bytes] of procedures) files.add(name, bytes);
  target.samples.use_procedures(files);
  active.changed(target.samples.source_names());
  procedures = undefined;
}
async function run(request: Request) {
  const { id } = request;
  // Reading a fresh drop needs neither a second copy of its samples
  // nor the project module. The first edit still uses prepareProject.
  if (
    request.kind === "command" &&
    request.action.type === "arrays" &&
    table &&
    project?.input
  ) {
    const arrays = table.columns.map((column) => ({
      ...column,
      path: "root." + column.name,
      displayed: true,
    }));
    send({ kind: "command", id, reply: { arrays, quickTable: true } });
    return;
  }
  if (request.kind === "command") {
    const { action } = request;
    // On a fresh drop the Quick Plot module already has the arrays.
    // Rebuild only the selected cache. The main thread restored the graph.
    if (action.type === "plot" && action.selection && project?.input && table) {
      const pending = action.selection.bars
        ? table.samples.prepare_bars(
            JSON.stringify(action.selection),
            workBudget(),
          )
        : undefined;
      table.samples.set_bars(pending);
      send({ kind: "command", id, reply: {} });
      return;
    }
    if (action.type === "forget") {
      undo.forget(action.ids);
      send({ kind: "command", id, reply: {} });
      return;
    }
    // A size check must not reread a large drop or load the project
    // module just to find out that the arrays exceed the undo limit.
    if (action.type === "undoSize" && (!table || project?.input)) {
      send({
        kind: "command",
        id,
        reply: { bytes: table?.samples.stored_bytes() ?? 0 },
      });
      return;
    }
    if (
      action.type === "checkpoint" &&
      project?.input &&
      table &&
      table.samples.stored_bytes() > undoLimit
    ) {
      send({ kind: "command", id, reply: {} });
      return;
    }
  }
  if (request.kind === "command" || request.kind === "import") {
    const module = await startup;
    if (module instanceof Error) throw module;
    const backend = await import("../wasm/projects.js");
    await backend.default();
    if (!table || !project) {
      project = new ProjectSession();
      table = {
        name: "",
        summary: "",
        samples: backend.Samples.blank(),
        columns: [],
      };
    }
    try {
      await prepareProject(project, table, request.graph);
    } catch (error) {
      // An optional checkpoint must not prevent the original Quick Plot
      // session from processing a fit if an upgrade cannot fit in memory.
      if (request.kind !== "command" || request.action.type !== "checkpoint")
        throw error;
      send({ kind: "command", id, reply: {} });
      return;
    }
    if (request.kind === "command") {
      if (
        request.action.type === "run" ||
        request.action.type === "editor" ||
        request.action.type === "edit"
      )
        await installProcedures(project, table);
      const { samples } = table;
      if (!(samples instanceof backend.Samples))
        throw new Error("Project is not ready");
      const { action, graph } = request;
      if (action.type === "checkpoint") {
        const reserve = action.fitY ? samples.fit_reserve(action.fitY) : 0;
        const checkpoint = undo.remember(
          samples,
          table,
          importBudget(),
          reserve,
        );
        send({ kind: "command", id, reply: { checkpoint } });
      } else if (action.type === "undoSize") {
        send({
          kind: "command",
          id,
          reply: { bytes: undo.size(samples, table) },
        });
      } else if (action.type === "restore") {
        const reply = undo.restore(
          samples,
          table,
          action.id,
          graph,
          workBudget(),
        );
        project.changed(samples.source_names());
        send({ kind: "command", id, reply });
      } else if (action.type === "editor") {
        const index = JSON.parse(samples.editor_index()) as NameIndex;
        if (functions)
          index.entries.push(
            ...(JSON.parse(functions.index()) as FunctionEntry[]),
          );
        const editor = {
          connected: Array.from(project.sources.entries(), ([name]) => name),
          index,
          history: samples.history(action.text),
          procedures: JSON.parse(samples.procedure_text()) as Record<
            string,
            string
          >,
        };
        send({ kind: "command", id, reply: { editor } });
      } else if (action.type === "arrays") {
        send({
          kind: "command",
          id,
          reply: { arrays: tableIndex(samples, table) },
        });
      } else if (action.type === "edit") {
        const suffix = action.historyBytes ?? 0;
        if (!Number.isSafeInteger(suffix) || suffix < 0)
          throw new Error("Invalid history size");
        const recorded = tableCommands(
          action.edit,
          tableIndex(samples, table),
          samples.root_paths(),
        );
        const reply = JSON.parse(
          samples.table_edit(
            recorded,
            graph && JSON.stringify(graph),
            Math.max(0, workBudget() - suffix),
          ),
        ) as import("./messages").CommandReply;
        project.changed(samples.source_names());
        const arrays = tableIndex(samples, table, true);
        send({
          kind: "command",
          id,
          reply: {
            ...reply,
            arrays,
            columns: table.columns,
            paths: samples.root_paths(),
            recorded,
          },
        });
      } else if (action.type === "history") {
        send({
          kind: "command",
          id,
          reply: { history: samples.history(action.text) },
        });
      } else if (action.type === "plot") {
        if (graph && !graph.axes.bars)
          samples.check_plot(JSON.stringify(graph));
        const pending = graph?.axes.bars
          ? samples.prepare_graph_bars(JSON.stringify(graph), workBudget())
          : undefined;
        if (pending) {
          try {
            for (const [step, op] of pending.operations().entries())
              await apply(id, step, op);
          } catch (error) {
            pending.free();
            throw error;
          }
        }
        samples.set_bars(pending);
        send({ kind: "command", id, reply: {} });
      } else if (action.type === "overlay") {
        send({
          kind: "command",
          id,
          reply: { curve: samples.fitOverlay(action.path) },
        });
      } else if (action.type === "run") {
        const reply = JSON.parse(
          samples.command(
            action.text,
            graph && JSON.stringify(graph),
            undo.retained,
          ),
        ) as import("./messages").CommandReply & {
          changed: boolean;
          edited?: string;
        };
        if (reply.edited) {
          const i = table.columns.findIndex((c) => c.name === reply.edited);
          const old = table.columns[i];
          if (old) {
            const json = samples.quick_column(old.name);
            const column = json ? (JSON.parse(json) as Column) : undefined;
            if (
              column &&
              column.count === old.count &&
              column.type === old.type
            ) {
              formatExtremes(column);
              table.columns = table.columns.with(i, column);
            } else {
              // Discard the shared row range and selectors together.
              table.columns = [];
            }
            reply.quickColumns = table.columns;
          }
        }
        if (reply.changed) {
          project.changed(samples.source_names());
          reply.paths = samples.root_paths();
        }
        send({ kind: "command", id, reply });
      }
      return;
    }
  }
  if (request.kind === "import") {
    const module = await startup;
    if (module instanceof Error) throw module;
    const sources = new Sources(
      new Map([...(project?.sources.entries() ?? []), ...request.sources]),
    );
    if (!project || !table) throw new Error("Missing project");
    const backend = await import("../wasm/projects.js");
    const { memory } = await backend.default();
    const samples = table.samples;
    if (!(samples instanceof backend.Samples))
      throw new Error("Project is not ready");
    const paths = await runImport(
      samples,
      memory,
      sources,
      request.command,
      2_000_000_000 - importBudget(),
      checkCancelled,
      backend.CsvInput,
    );
    project.changed(samples.source_names());
    send({ kind: "imported", id, paths });
    return;
  }
  if (request.kind === "project") {
    const action = request.project;
    if (action.action === "open") {
      const module = await startup;
      if (module instanceof Error) throw module;
      const next = await ProjectSession.open(action.dir, importBudget());
      undo.forget();
      table?.samples.free();
      functions?.free();
      table = next.table;
      functions = next.functions;
      procedures = undefined;
      project = next.project;
      send({ kind: "project", id, project: next.info });
    } else {
      if (!project || !table) throw new Error("No project is open");
      if (action.action === "save") {
        await prepareProject(project, table, action.graph);
        await installProcedures(project, table);
      }
      const info =
        action.action === "save"
          ? await project.save(
              action.dir,
              table.samples,
              action.commands ?? "",
              action.graph,
            )
          : await project.bind(action.name, action.dir);
      send({ kind: "project", id, project: info });
    }
    return;
  }
  if (request.kind === "functions") {
    const module = await startup;
    if (module instanceof Error) throw module;
    functions ??= new FunctionSession();
    // Use the runner's estimate for the entire set before any Blob read.
    let remaining = importBudget();
    for (const { file } of request.files) {
      const cost = FunctionSession.procedure_memory(file.size);
      if (cost === undefined || cost > remaining) {
        throw new Error("E5007: procedure files exceed the memory budget");
      }
      remaining -= cost;
    }
    const staged = new FunctionFiles();
    const snapshot = new Map<string, Uint8Array>();
    try {
      for (const { name, file } of request.files) {
        const bytes = await file.arrayBuffer();
        if (bytes.byteLength !== file.size) {
          throw new Error("E5007: procedure changed during read");
        }
        const source = new Uint8Array(bytes);
        snapshot.set(name, source);
        staged.add(name, source);
      }
      const entries = JSON.parse(functions.replace(staged)) as FunctionEntry[];
      procedures = snapshot;
      send({ kind: "functions", id, functions: entries });
    } finally {
      staged.free();
    }
    return;
  }
  if (request.kind === "inspect") {
    const samples = await read(request.file, true, request.overrides);
    try {
      const table = describe(samples, request.file.name);
      const columns = table.columns.slice(0, 8);
      const names = columns.map((column) => column.name);
      const rows = Math.min(columns[0]?.count ?? 0, 5);
      const { buffer } = samples.cells(JSON.stringify(names), 0, rows);
      if (!(buffer instanceof ArrayBuffer))
        throw new Error("Expected a transferable buffer");
      send({
        kind: "inspected",
        id,
        summary: table.summary,
        columns,
        partial: request.file.size > SAMPLE,
        cells: buffer,
      });
    } finally {
      samples.free();
    }
    return;
  }
  if (request.kind === "open" || request.kind === "preview") {
    const preview = request.kind === "preview";
    if (request.kind === "open" && request.correction && table && project) {
      const { previous, fresh, graph } = request.correction;
      await prepareProject(project, table, graph);
      const backend = await import("../wasm/projects.js");
      const prior = table.samples;
      if (!(prior instanceof backend.Samples))
        throw new Error("Missing original table");
      const samples = await read(
        request.file,
        false,
        request.overrides,
        undefined,
        backend,
      );
      try {
        if (!(samples instanceof backend.Samples))
          throw new Error("Missing corrected table");
        const next = describe(samples, request.file.name);
        const original = new Set(table.columns.map((c) => c.name));
        const replace =
          original.size === next.columns.length &&
          next.columns.every((c) => original.has(c.name));
        samples.relocate(replace ? previous : fresh);
        await plot(id, next, firstPlot(next, request.histogram), false, () => {
          samples.accept_correction(prior, replace);
        });
        prior.free();
        table = next;
        project.changed(samples.source_names());
      } catch (error) {
        samples.free();
        throw error;
      }
      return;
    }
    // Keep the accepted byte slices in immutable Blobs. The optional
    // project module can then take over without reopening the source.
    const parts: Blob[] | undefined =
      !preview && request.capture ? [] : undefined;
    const samples = await read(request.file, preview, request.overrides, parts);
    try {
      const next = describe(samples, request.file.name);
      await plot(id, next, firstPlot(next, request.histogram), preview);
      if (preview) {
        samples.free();
        return;
      }
      undo.forget();
      table?.samples.free();
      table = next;
      functions?.free();
      functions = undefined;
      procedures = undefined;
      project = ProjectSession.drop(
        parts
          ? new File(parts, request.file.name, {
              lastModified: request.file.lastModified,
            })
          : request.file,
        request.overrides,
      );
    } catch (error) {
      samples.free();
      throw error;
    }
    return;
  }
  if (!table) throw new Error("No file is open");
  if (request.kind === "arrayCells") {
    const { row, rows, columns } = request;
    if (
      !Number.isSafeInteger(row) ||
      row < 0 ||
      row > 0xffffffff ||
      !Number.isSafeInteger(rows) ||
      rows < 1 ||
      rows > maxRows ||
      columns.length < 1 ||
      columns.length > maxColumns
    )
      throw new Error("Invalid table range");
    const samples = table.samples;
    let bytes: Uint8Array;
    if (project?.input) {
      const names = columns.map(({ path, index, coordinate }) => {
        if (!path.startsWith("root.") || index !== undefined || coordinate)
          throw new Error("Invalid table range");
        return path;
      });
      bytes = samples.cells(JSON.stringify(names), row, rows);
    } else {
      const backend = await import("../wasm/projects.js");
      if (!(samples instanceof backend.Samples))
        throw new Error("Project is not ready");
      bytes = samples.table_cells(JSON.stringify(columns), row, rows);
    }
    const { buffer } = bytes;
    if (!(buffer instanceof ArrayBuffer))
      throw new Error("Expected a transferable buffer");
    send({ kind: "cells", id, cells: buffer });
    return;
  }
  if (
    project &&
    !project.input &&
    (request.kind === "select" ||
      request.kind === "cells" ||
      request.kind === "fit")
  ) {
    const backend = await import("../wasm/projects.js");
    const samples = table.samples;
    if (!(samples instanceof backend.Samples))
      throw new Error("Project is not ready");
    const folder = samples.table_scope();
    try {
      await display(table, request);
    } finally {
      samples.table_scope(folder);
    }
    return;
  }
  return display(table, request);
}

async function display(
  table: Table,
  request: Extract<
    Request,
    { kind: "select" | "fit" | "hover" | "cells" | "points" }
  >,
) {
  const { id } = request;
  if (request.kind === "select") return plot(id, table, request.selection);
  if (request.kind === "fit") {
    const fit = JSON.parse(
      table.samples.quick_fit(JSON.stringify(request.options), workBudget()),
    ) as FitResult;
    send({ kind: "fit", id, fit });
    return;
  }
  if (request.kind === "hover") {
    const json = table.samples.hover(
      JSON.stringify(request.paths),
      JSON.stringify(request.options),
    );
    send({ kind: "hover", id, hits: JSON.parse(json) as Hit[] });
    return;
  }
  if (request.kind === "cells") {
    const { row, rows, column, columns } = request.range;
    const width = table.columns.length;
    const height = table.columns[0]?.count ?? 0;
    if (
      ![row, rows, column, columns].every(Number.isSafeInteger) ||
      row < 0 ||
      column < 0 ||
      rows <= 0 ||
      columns <= 0 ||
      row + rows > height ||
      column + columns > width
    )
      throw new Error("Invalid table range");
    const names = table.columns
      .slice(column, column + columns)
      .map((c) => c.name);
    const { buffer } = table.samples.cells(JSON.stringify(names), row, rows);
    if (!(buffer instanceof ArrayBuffer))
      throw new Error("Expected a transferable buffer");
    send({ kind: "cells", id, cells: buffer });
    return;
  }
  const { paths, target } = request;
  // Pack all traces at their shared resolution into one transferable buffer.
  const counts = new Uint32Array(paths.length);
  const json = JSON.stringify(paths);
  const { buffer } = table.samples.scaled_points(
    json,
    counts,
    target.kind === "screen" ? target.columns : 0,
    target.xRange?.[0],
    target.xRange?.[1],
    !!target.logX,
    !!target.logY,
    target.kind === "svg" ? target.widthPt : undefined,
  );
  if (!(buffer instanceof ArrayBuffer))
    throw new Error("Expected a transferable buffer");
  send({ kind: "points", id, points: buffer, counts: [...counts] });
}

globalThis.onmessage = ({ data }: MessageEvent<MainMessage>) => {
  if (data.kind === "applied") {
    reply?.(data);
  } else if (data.kind === "cancel") {
    if (data.id === active) cancelled = true;
  } else if (active !== undefined) {
    send({
      kind: "failed",
      id: data.id,
      error: "Another request is in progress",
    });
  } else {
    active = data.id;
    cancelled = false;
    void run(data)
      .catch((error: unknown) => {
        send({
          kind: "failed",
          id: data.id,
          error: error instanceof Error ? error.message : String(error),
        });
      })
      .finally(() => {
        active = undefined;
      });
  }
};
