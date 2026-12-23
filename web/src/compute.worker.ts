import { runImport } from "./imports";
import { Sources } from "./source";
import type { FitResult } from "./fit";
import type { Hit } from "./hover";
import { maxFileSize } from "./messages";
import init, {
  CsvInput,
  CsvStream,
  FunctionFiles,
  FunctionSession,
  type Samples,
} from "../wasm/compute.js";
import type { FunctionEntry } from "./language-messages";
import {
  initialSelection,
  categorySelection,
  lineColumns,
  type Selection,
  type Column,
} from "./selection";
import type { GraphOperation } from "./graph";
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
  samples: Samples;
  columns: Column[];
  summary: string;
  name: string;
};
let table: Table | undefined;
let functions: FunctionSession | undefined;
let active: number | undefined;
let cancelled = false;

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

// Keep the current plot until its replacement succeeds. The runner
// already reserves the active command arrays and procedure snapshot.
function importBudget(): number {
  return Math.max(
    0,
    (functions?.procedure_budget() ?? 2_000_000_000) -
      (table?.samples.stored_bytes() ?? 0),
  );
}

async function incremental(file: File, budget: number) {
  const reader = new CsvStream(file.size, budget);
  try {
    for (let start = 0; start < file.size; start += CHUNK) {
      const bytes = await file.slice(start, start + CHUNK).arrayBuffer();
      checkCancelled();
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

async function read(file: File, preview = false, overrides?: Overrides) {
  const module = await startup;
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
        const reader = await incremental(file, budget);
        const result = reader?.finish(file.name, BigInt(file.lastModified));
        if (result) return result;
      }
      // Another format, or a late ambiguity. Full detection sees the entire file.
      input = new CsvInput(file.size, budget);
      const address = input.address();
      for (let start = 0; start < file.size; start += CHUNK) {
        const bytes = await file.slice(start, start + CHUNK).arrayBuffer();
        checkCancelled();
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

function describe(samples: Samples, name: string): Table {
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
  for (const column of columns) {
    if (column.type !== "datetime") continue;
    for (const key of ["min", "max"] as const) {
      const value = column[key];
      if (typeof value === "number")
        column[key] = new Date(value * 1000)
          .toISOString()
          .slice(0, 19)
          .replace("T", " ");
    }
  }
  return { samples, name, columns, summary: parts.join(" · ") };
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
    const pending = samples.prepare_bars(JSON.stringify(selection));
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
    send({ kind: "opened", id, info: { columns, summary, selection } });
  }
}

async function run(request: Request) {
  const { id } = request;
  if (request.kind === "import") {
    const module = await startup;
    if (module instanceof Error) throw module;
    functions ??= new FunctionSession();
    const paths = await runImport(
      functions,
      module.memory,
      new Sources(new Map(request.sources)),
      request.command,
      table?.samples.stored_bytes() ?? 0,
      checkCancelled,
    );
    send({ kind: "imported", id, paths });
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
    try {
      for (const { name, file } of request.files) {
        const bytes = await file.arrayBuffer();
        if (bytes.byteLength !== file.size) {
          throw new Error("E5007: procedure changed during read");
        }
        staged.add(name, new Uint8Array(bytes));
      }
      const entries = JSON.parse(functions.replace(staged)) as FunctionEntry[];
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
    const samples = await read(request.file, preview, request.overrides);
    try {
      const next = describe(samples, request.file.name);
      await plot(id, next, firstPlot(next, request.histogram), preview);
      if (preview) {
        samples.free();
        return;
      }
      table?.samples.free();
      table = next;
    } catch (error) {
      samples.free();
      throw error;
    }
    return;
  }
  if (!table) throw new Error("No file is open");
  if (request.kind === "select") return plot(id, table, request.selection);
  if (request.kind === "fit") {
    const fit = JSON.parse(
      table.samples.quick_fit(
        JSON.stringify(request.options),
        functions?.procedure_budget(),
      ),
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
