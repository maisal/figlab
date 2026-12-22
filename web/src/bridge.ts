import init, { Renderer, apply_operation, plot_width } from "../wasm/render.js";
import type { Graph } from "./graph";
import type { Selection } from "./selection";
import type {
  Applied,
  Request,
  Target,
  WorkerMessage,
  PlotInfo,
  Lines,
  Cells,
  TableRange,
} from "./messages";

export type Plot = PlotInfo & { graph: Graph };
export type TableCells = (string | number | null)[][];
export interface PlotBridge {
  /** Replace the current plot only after all graph operations succeed. */
  open(file: File): Promise<Plot>;
  /** Plot different columns from the same in-memory table. */
  select(selection: Selection): Promise<Plot>;
  /** Read a small window in source column order. */
  cells(range: TableRange): Promise<TableCells>;
  /** Supply the plot width in device pixels. Read the view only during paint. */
  draw(widthPx: number, paint: (view: DataView) => void): Promise<void>;
  /** Request a fresh selection at export resolution. */
  svg(): Promise<string>;
  dispose(): void;
}

export async function createPlotBridge(): Promise<PlotBridge> {
  const [{ memory }, font] = await Promise.all([
    init(),
    fetch(new URL("fonts/Arimo-Regular.ttf", document.baseURI)),
  ]);
  if (!font.ok) throw new Error("Cannot load the Arimo font");
  const renderer = new Renderer(new Uint8Array(await font.arrayBuffer()));
  const worker = new Worker(new URL("./compute.worker.ts", import.meta.url), {
    type: "module",
  });

  let graph: Graph | undefined;
  let counter = 0;
  let pending: ((reason: Error) => void) | undefined;
  let closed: Error | undefined;

  function stop(reason: Error) {
    if (closed) return;
    closed = reason;
    worker.terminate();
    renderer.free();
    pending?.(reason);
  }
  worker.onerror = (event) => {
    stop(new Error(event.message || "Compute worker failed"));
  };
  worker.onmessageerror = () => {
    stop(new Error("Invalid worker message"));
  };

  // Each change uses a private graph until the worker confirms it.
  // Queued reads depend on that change. A fresh drop starts a new chain.
  let tail = Promise.resolve();
  let opening: Promise<unknown> | undefined;
  function schedule<T>(
    task: () => Promise<T>,
    kind: "open" | "select" | "read" = "read",
  ) {
    const dependency = kind === "open" ? undefined : opening;
    const result = tail.then(async () => {
      if (dependency) await dependency;
      if (closed) throw closed;
      return task();
    });
    if (kind !== "read") opening = result;
    const clear = () => {
      if (tail === next) opening = undefined;
    };
    const next = result.then(clear, clear);
    tail = next;
    return result;
  }

  function request(message: Request) {
    return new Promise<Plot | Lines | Cells>((resolve, reject) => {
      pending = reject;
      // A fresh graph model belongs to this drop until the worker commits.
      let model = "[]";
      worker.onmessage = ({ data }: MessageEvent<WorkerMessage>) => {
        if (data.id !== message.id || closed) return;
        if (data.kind === "apply") {
          const reply: Applied = {
            kind: "applied",
            id: data.id,
            step: data.step,
          };
          try {
            model = apply_operation(model, JSON.stringify(data.operation));
          } catch (error) {
            reply.error =
              error instanceof Error ? error.message : String(error);
          }
          worker.postMessage(reply);
          return;
        }
        pending = undefined;
        worker.onmessage = null;
        if (data.kind === "failed") reject(new Error(data.error));
        else if (data.kind === "points" || data.kind === "cells") resolve(data);
        else {
          const [next] = JSON.parse(model) as Graph[];
          if (next) resolve({ graph: next, ...data.info });
          else reject(new Error("Missing graph"));
        }
      };
      worker.postMessage(message);
    });
  }

  async function selectLines(target: Target) {
    if (!graph?.traces.length) throw new Error("No file is open");
    const lines = await request({
      kind: "points",
      id: ++counter,
      paths: graph.traces.map(({ x, y }) => [x, y]),
      target,
    });
    if (!("points" in lines)) throw new Error("Missing points");
    return {
      points: new Float64Array(lines.points),
      counts: new Uint32Array(lines.counts),
    };
  }

  function update(message: Extract<Request, { kind: "open" | "select" }>) {
    return schedule(async () => {
      const result = await request(message);
      if (!("graph" in result)) throw new Error("Missing graph");
      graph = result.graph;
      return { ...result, graph: structuredClone(graph) };
    }, message.kind);
  }

  return {
    open(file) {
      return update({ kind: "open", id: ++counter, file });
    },
    select(selection) {
      return update({ kind: "select", id: ++counter, selection });
    },
    cells(range) {
      return schedule(async () => {
        const data = await request({ kind: "cells", id: ++counter, range });
        if (!("cells" in data)) throw new Error("Missing cells");
        return JSON.parse(new TextDecoder().decode(data.cells)) as TableCells;
      });
    },
    draw(widthPx, paint) {
      return schedule(async () => {
        const columns = Math.ceil(widthPx);
        if (!(columns >= 1 && columns <= 0xffffffff))
          throw new Error("Invalid plot width");
        const { points, counts } = await selectLines({
          kind: "screen",
          columns,
        });
        const address = renderer.draw_lines(
          JSON.stringify(graph),
          points,
          counts,
        );
        const length = renderer.draw_len();
        // A wasm allocation can detach the old buffer. Read it only now.
        paint(new DataView(memory.buffer, address, length));
      });
    },
    svg() {
      return schedule(async () => {
        if (!graph) throw new Error("No file is open");
        const json = JSON.stringify(graph);
        const { points, counts } = await selectLines({
          kind: "svg",
          widthPt: plot_width(json),
        });
        return renderer.export_svg_lines(json, points, counts);
      });
    },
    dispose() {
      stop(new Error("Plot bridge closed"));
    },
  };
}
