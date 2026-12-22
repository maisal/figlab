import init, { CsvInput, type Samples } from "../wasm/compute.js";
import {
  initialSelection,
  lineColumns,
  type Selection,
  type Column,
} from "./selection";
import type { GraphOperation } from "./graph";
import type { Applied, MainMessage, Request, WorkerMessage } from "./messages";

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
let busy = false;
let reply: ((message: Applied) => void) | undefined;

function send(message: WorkerMessage) {
  const transfer =
    message.kind === "points"
      ? [message.points]
      : message.kind === "cells"
        ? [message.cells]
        : [];
  globalThis.postMessage(message, { transfer });
}

async function read(file: File) {
  const module = await startup;
  if (module instanceof Error) throw module;
  const { memory } = module;
  let input: CsvInput | undefined;
  try {
    if (file.size > 0x7fffffff) throw new Error("the file is too large");
    input = new CsvInput(file.size);
    const address = input.address();
    const size = 1024 * 1024;
    for (let start = 0; start < file.size; start += size) {
      const bytes = await file.slice(start, start + size).arrayBuffer();
      new Uint8Array(memory.buffer, address + start, bytes.byteLength).set(
        new Uint8Array(bytes),
      );
    }
  } catch (error) {
    input?.free();
    const reason =
      error instanceof Error && error.message
        ? error.message
        : "cannot read CSV data";
    throw new Error(`E5007: cannot read or write '${file.name}': ${reason}`, {
      cause: error,
    });
  }
  // finish consumes the allocation even if the parser rejects the file.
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

async function plot(id: number, source: Table, selection: Selection | null) {
  if (!selection)
    throw new Error(
      `E5007: cannot read or write '${source.name}': a line plot needs an X column and a numeric Y column`,
    );
  const { x, y } = selection;
  const choices = lineColumns(source.columns);
  if (
    !choices.x.has(x) ||
    !y.length ||
    y.some((key) => key === x || !choices.y.has(key)) ||
    new Set(y).size !== y.length
  )
    throw new Error("Invalid column selection");
  const { samples, columns, summary } = source;
  await apply(id, 0, samples.create_graph(x, y.length > 1));
  for (const [index, name] of y.entries()) {
    await apply(id, index + 1, samples.add_trace(x, name, index));
  }
  send({ kind: "opened", id, info: { columns, summary, selection } });
}

async function run(request: Request) {
  const { id } = request;
  if (request.kind === "open") {
    const samples = await read(request.file);
    try {
      const next = describe(samples, request.file.name);
      await plot(id, next, initialSelection(next.columns));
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
  const { buffer } = table.samples.points(
    JSON.stringify(paths),
    counts,
    target.kind === "screen" ? target.columns : 0,
    target.kind === "svg" ? target.widthPt : undefined,
  );
  if (!(buffer instanceof ArrayBuffer))
    throw new Error("Expected a transferable buffer");
  send({ kind: "points", id, points: buffer, counts: [...counts] });
}

globalThis.onmessage = ({ data }: MessageEvent<MainMessage>) => {
  if (data.kind === "applied") {
    reply?.(data);
  } else if (busy) {
    send({
      kind: "failed",
      id: data.id,
      error: "Another request is in progress",
    });
  } else {
    busy = true;
    void run(data)
      .catch((error: unknown) => {
        send({
          kind: "failed",
          id: data.id,
          error: error instanceof Error ? error.message : String(error),
        });
      })
      .finally(() => {
        busy = false;
      });
  }
};
