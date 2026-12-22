import init, { Renderer, apply_operation, plot_width } from "../wasm/render.js";
import type { Graph } from "./graph";
import type { Applied, Request, Target, WorkerMessage } from "./messages";

export interface PlotBridge {
  /** Replace the current plot only after both graph operations succeed. */
  open(file: File): Promise<Graph>;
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

  // Serialize all requests. Only a drop is a dependency of later draws and
  // exports. An empty queue lets the caller use the last successful plot.
  let tail = Promise.resolve();
  let opening: Promise<unknown> | undefined;
  function schedule<T>(task: () => Promise<T>, fresh = false) {
    const dependency = fresh ? undefined : opening;
    const result = tail.then(async () => {
      if (dependency) await dependency;
      if (closed) throw closed;
      return task();
    });
    if (fresh) opening = result;
    const clear = () => {
      if (tail === next) opening = undefined;
    };
    const next = result.then(clear, clear);
    tail = next;
    return result;
  }

  function request(message: Request) {
    return new Promise<Graph | ArrayBuffer>((resolve, reject) => {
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
        else if (data.kind === "points") resolve(data.points);
        else {
          const [next] = JSON.parse(model) as Graph[];
          if (next) resolve(next);
          else reject(new Error("Missing graph"));
        }
      };
      worker.postMessage(message);
    });
  }

  async function select(target: Target) {
    const trace = graph?.traces[0];
    if (!trace) throw new Error("No file is open");
    const points = await request({
      kind: "points",
      id: ++counter,
      x: trace.x,
      y: trace.y,
      target,
    });
    if (!(points instanceof ArrayBuffer)) throw new Error("Missing points");
    return new Float64Array(points);
  }

  return {
    open(file) {
      return schedule(async () => {
        const result = await request({ kind: "open", id: ++counter, file });
        if (result instanceof ArrayBuffer) throw new Error("Missing graph");
        graph = result;
        return structuredClone(graph);
      }, true);
    },
    draw(widthPx, paint) {
      return schedule(async () => {
        const columns = Math.ceil(widthPx);
        if (!(columns >= 1 && columns <= 0xffffffff))
          throw new Error("Invalid plot width");
        const points = await select({ kind: "screen", columns });
        const address = renderer.draw(JSON.stringify(graph), points);
        const length = renderer.draw_len();
        // A wasm allocation can detach the old buffer. Read it only now.
        paint(new DataView(memory.buffer, address, length));
      });
    },
    svg() {
      return schedule(async () => {
        if (!graph) throw new Error("No file is open");
        const json = JSON.stringify(graph);
        const points = await select({ kind: "svg", widthPt: plot_width(json) });
        return renderer.export_svg(json, points);
      });
    },
    dispose() {
      stop(new Error("Plot bridge closed"));
    },
  };
}
