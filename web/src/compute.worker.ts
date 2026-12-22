import init, { CsvInput, type Samples } from "../wasm/compute.js";
import type { GraphOperation } from "./graph";
import type { Applied, MainMessage, Request, WorkerMessage } from "./messages";

// Start the download with the worker. Report a load failure on the first drop.
const startup = init().catch(
  (error: unknown) => new Error("Cannot load compute wasm", { cause: error }),
);

let samples: Samples | undefined;
let busy = false;
let reply: ((message: Applied) => void) | undefined;

function send(message: WorkerMessage) {
  const transfer = message.kind === "points" ? [message.points] : [];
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

async function run(request: Request) {
  const { id } = request;
  if (request.kind === "open") {
    const next = await read(request.file);
    try {
      await apply(id, 0, next.create_graph());
      await apply(id, 1, next.add_trace());
    } catch (error) {
      next.free();
      throw error;
    }
    samples?.free();
    samples = next;
    send({ kind: "opened", id });
    return;
  }
  if (!samples) throw new Error("No file is open");
  const { x, y, target } = request;
  // wasm-bindgen copies only the selected pairs out of compute memory.
  const { buffer } =
    target.kind === "screen"
      ? samples.points(x, y, target.columns)
      : samples.points(x, y, 0, target.widthPt);
  if (!(buffer instanceof ArrayBuffer))
    throw new Error("Expected a transferable buffer");
  send({ kind: "points", id, points: buffer });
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
