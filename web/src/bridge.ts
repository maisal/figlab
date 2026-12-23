import type { Sources } from "./source";
import type { FitRequest, FitResult } from "./fit";
import type { Hit, HoverQuery } from "./hover";
import init, { Renderer, apply_operation, plot_width } from "../wasm/render.js";
import { applyViewOperation, definedView } from "./view";
import type { Bounds } from "./navigation";
import type { Graph } from "./graph";
import type { FunctionEntry } from "./language-messages";
import type { Selection } from "./selection";
import type {
  Overrides,
  ImportSample,
  HoverPaths,
  Applied,
  Request,
  Target,
  WorkerMessage,
  PlotInfo,
  ProjectAction,
  ProjectInfo,
  Lines,
  Cells,
  TableRange,
} from "./messages";

export type Plot = PlotInfo & { graph: Graph };
export type TableCells = (string | number | null)[][];
export type Sample = Omit<ImportSample, "cells"> & { cells: TableCells };

export type ImportOptions = {
  signal: AbortSignal;
  preview: (view: DataView, rows: number) => void;
};
export type View = {
  bounds: Bounds | null;
  hidden: readonly string[];
  logX: boolean;
  logY: boolean;
};
export interface PlotBridge {
  /** Run one source or load command and return the committed project paths. */
  runImport(
    command: string,
    sources: Pick<Sources, "entries">,
    signal?: AbortSignal,
  ): Promise<string[]>;
  project(action: ProjectAction): Promise<ProjectInfo>;
  /** Replace the full set of saved procedures and return the new editor entries. */
  replaceFunctions(files: readonly File[]): Promise<FunctionEntry[]>;
  /** Replace the current plot only after all graph operations succeed. */
  open(
    file: File,
    options?: ImportOptions,
    overrides?: Overrides,
    histogram?: boolean,
  ): Promise<Plot>;
  /** Read the beginning of a file without touching the current graph or samples. */
  inspect(file: File, overrides: Overrides): Promise<Sample>;
  /** Plot different columns from the same in-memory table. */
  select(selection: Selection): Promise<Plot>;
  /** Fit the original samples in the selected interval. */
  fit: (options: FitRequest, signal: AbortSignal) => Promise<FitResult>;
  /** Find original samples in the current plot, even between decimated points. */
  hover: (paths: HoverPaths, options: HoverQuery) => Promise<Hit[]>;
  /** Read a small window in source column order. */
  cells(range: TableRange): Promise<TableCells>;
  /** Supply the plot width in device pixels. Read the view only during paint. */
  draw(
    widthPx: number,
    paint: (view: DataView, effective: Bounds) => void,
    view?: View,
    fit?: FitResult | null,
  ): Promise<void>;
  /** Store the current plot ranges, scales and visibility through Rust. */
  applyView(view: View): Promise<Graph>;
  /** Request a fresh selection at export resolution. */
  svg(fit?: FitResult | null): Promise<string>;
  dispose(): void;
}

function curveFor(traces: Graph["traces"], fit?: FitResult | null) {
  if (!fit || !traces.some((t) => t.id === fit.series)) return;
  return Float64Array.from(fit.curve, (value) => value ?? NaN);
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
  // Queued plot reads depend on that change. A fresh drop starts a new
  // chain. A function save is independent of the last plot operation.
  let tail = Promise.resolve();
  let opening: Promise<unknown> | undefined;
  function schedule<T>(
    task: () => Promise<T>,
    kind: "open" | "select" | "read" | "functions" | "import" = "read",
  ) {
    const dependency =
      kind === "select" || kind === "read" ? opening : undefined;
    const result = tail.then(async () => {
      if (dependency) await dependency;
      if (closed) throw closed;
      return task();
    });
    if (kind === "open" || kind === "select") opening = result;
    const clear = () => {
      if (tail === next) opening = undefined;
    };
    const next = result.then(clear, clear);
    tail = next;
    return result;
  }

  function request(
    message: Request,
    options?: ImportOptions | { signal: AbortSignal; preview?: undefined },
  ) {
    const cancel = () => {
      worker.postMessage({ kind: "cancel", id: message.id });
    };
    return new Promise<
      | Plot
      | Lines
      | Cells
      | ImportSample
      | { hits: Hit[] }
      | { fit: FitResult }
      | { functions: FunctionEntry[] }
      | { paths: string[] }
      | { project: ProjectInfo }
    >((resolve, reject) => {
      options?.signal.throwIfAborted();
      options?.signal.addEventListener("abort", cancel, { once: true });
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
        if (data.kind === "preview") {
          try {
            const [draft] = JSON.parse(model) as Graph[];
            if (!draft) throw new Error("Missing preview graph");
            const address = renderer.draw_lines(
              JSON.stringify(draft),
              new Float64Array(data.points),
              new Uint32Array(data.counts),
            );
            const length = renderer.draw_len();
            if (!options?.signal.aborted)
              options?.preview?.(
                new DataView(memory.buffer, address, length),
                data.rows,
              );
            resolve(data);
          } catch (error) {
            reject(
              error instanceof Error ? error : new Error("Preview failed"),
            );
          }
        } else if (data.kind === "failed") reject(new Error(data.error));
        else if (
          data.kind === "imported" ||
          data.kind === "project" ||
          data.kind === "functions" ||
          data.kind === "fit" ||
          data.kind === "hover" ||
          data.kind === "points" ||
          data.kind === "cells" ||
          data.kind === "inspected"
        )
          resolve(data);
        else {
          const [next] = JSON.parse(model) as Graph[];
          if (next) resolve({ graph: next, ...data.info });
          else reject(new Error("Missing graph"));
        }
      };
      worker.postMessage(message);
    }).finally(() => options?.signal.removeEventListener("abort", cancel));
  }

  async function selectLines(target: Target, source = graph) {
    if (!source) throw new Error("No file is open");
    const lines = await request({
      kind: "points",
      id: ++counter,
      paths: source.traces.map(({ x, y }) => [x, y]),
      target,
    });
    if (!("points" in lines)) throw new Error("Missing points");
    return {
      points: new Float64Array(lines.points),
      counts: new Uint32Array(lines.counts),
    };
  }

  function update(
    message: Extract<Request, { kind: "open" | "select" }>,
    options?: ImportOptions,
  ) {
    return schedule(async () => {
      if (
        message.kind === "open" &&
        options &&
        message.file.size > 1024 * 1024
      ) {
        try {
          await request(
            {
              kind: "preview",
              file: message.file,
              id: ++counter,
              overrides: message.overrides,
              histogram: message.histogram,
            },
            options,
          );
        } catch {
          // A short prefix may contain only metadata. Full detection decides.
          if (closed) throw closed;
        }
        if (options.signal.aborted) throw new Error("Import cancelled");
      }
      const result = await request(message, options);
      if (!("graph" in result)) throw new Error("Missing graph");
      graph = result.graph;
      return { ...result, graph: structuredClone(graph) };
    }, message.kind);
  }

  return {
    runImport(command, sources, signal) {
      const bindings = [...sources.entries()];
      return schedule(async () => {
        const data = await request(
          { kind: "import", id: ++counter, command, graph, sources: bindings },
          signal && { signal },
        );
        if (!("paths" in data)) throw new Error("Missing import index");
        return data.paths;
      }, "import");
    },
    project(action) {
      return schedule(
        async () => {
          const project =
            action.action === "save" ? { ...action, graph } : action;
          const result = await request({
            kind: "project",
            id: ++counter,
            project,
          });
          if (!("project" in result)) throw new Error("Missing project");
          if (action.action === "open")
            graph = structuredClone(result.project.plot?.graph);
          return result.project;
        },
        action.action === "open" ? "open" : "read",
      );
    },
    replaceFunctions(snapshot) {
      const files = snapshot.map((file) => ({ name: file.name, file }));
      return schedule(async () => {
        const data = await request({ kind: "functions", id: ++counter, files });
        if (!("functions" in data)) throw new Error("Missing function index");
        return data.functions;
      }, "functions");
    },
    open(file, options, overrides, histogram) {
      return update(
        {
          kind: "open",
          id: ++counter,
          file,
          overrides,
          histogram,
          capture: "showDirectoryPicker" in globalThis,
        },
        options,
      );
    },
    inspect(file, overrides) {
      return schedule(async () => {
        const data = await request({
          kind: "inspect",
          id: ++counter,
          file,
          overrides,
        });
        if (!("partial" in data)) throw new Error("Missing import sample");
        return {
          ...data,
          cells: JSON.parse(new TextDecoder().decode(data.cells)) as TableCells,
        };
      });
    },
    select(selection) {
      return update({ kind: "select", id: ++counter, selection });
    },
    fit(options, signal) {
      return schedule(async () => {
        // A replaced panel can still have a fit waiting behind a draw.
        signal.throwIfAborted();
        const data = await request({ kind: "fit", id: ++counter, options });
        if (!("fit" in data)) throw new Error("Missing fit result");
        return data.fit;
      });
    },
    hover(paths, options) {
      return schedule(async () => {
        const data = await request({
          kind: "hover",
          id: ++counter,
          paths,
          options,
        });
        if (!("hits" in data)) throw new Error("Missing point query result");
        return data.hits;
      });
    },
    cells(range) {
      return schedule(async () => {
        const data = await request({ kind: "cells", id: ++counter, range });
        if (!("cells" in data)) throw new Error("Missing cells");
        return JSON.parse(new TextDecoder().decode(data.cells)) as TableCells;
      });
    },
    draw(widthPx, paint, view, fit) {
      return schedule(async () => {
        const columns = Math.ceil(widthPx);
        if (!(columns >= 1 && columns <= 0xffffffff))
          throw new Error("Invalid plot width");
        if (!graph) throw new Error("No file is open");
        const current = view ?? definedView(graph);
        const traces = graph.traces.filter(
          (t) => !current.hidden.includes(t.id),
        );
        const visible = { ...graph, traces };
        const bounds = current.bounds;
        const logX = current.logX;
        const logY = current.logY;
        const { points, counts } = await selectLines(
          {
            kind: "screen",
            columns,
            logX,
            logY,
            xRange: bounds ? [bounds[0], bounds[1]] : undefined,
          },
          visible,
        );
        // A single click can hide the last positive series before the next
        // click isolates it. Keep the selected scales on an empty screen.
        const blankLog =
          current.hidden.length &&
          (logX || logY) &&
          points.length === 0 &&
          !visible.axes.bars;
        const address = renderer.draw_scaled(
          JSON.stringify(visible),
          points,
          counts,
          new Float64Array(bounds ?? (blankLog ? [0, 1, 0, 1] : [])),
          logX,
          logY,
          curveFor(traces, fit),
        );
        const effective = Array.from(renderer.view_bounds()) as Bounds;
        const length = renderer.draw_len();
        // A wasm allocation can detach the old buffer. Read it only now.
        paint(new DataView(memory.buffer, address, length), effective);
      });
    },
    applyView(view) {
      return schedule(async () => {
        if (!graph) throw new Error("No file is open");
        const model = apply_operation(
          JSON.stringify([graph]),
          JSON.stringify(applyViewOperation(graph, view)),
        );
        const [updated] = JSON.parse(model) as Graph[];
        if (!updated) throw new Error("Missing graph");
        // A user can click Apply while the first log frame is still pending.
        // Reject an empty automatic log scale before replacing the figure.
        if ((view.logX || view.logY) && !view.bounds && !view.hidden.length) {
          const { points } = await selectLines(
            {
              kind: "svg",
              widthPt: plot_width(JSON.stringify(updated)),
              logX: view.logX,
              logY: view.logY,
            },
            updated,
          );
          if (!points.length)
            throw new Error("Log scale needs positive data on each log axis");
        }
        graph = updated;
        return structuredClone(updated);
      });
    },
    svg(fit) {
      return schedule(async () => {
        if (!graph) throw new Error("No file is open");
        const json = JSON.stringify(graph);
        const { bounds, logX, logY } = definedView(graph);
        const traces = graph.traces.filter((t) => t.visible !== false);
        const { points, counts } = await selectLines(
          {
            kind: "svg",
            widthPt: plot_width(json),
            xRange: bounds ? [bounds[0], bounds[1]] : undefined,
            logX,
            logY,
          },
          { ...graph, traces },
        );
        return renderer.export_svg_lines(
          json,
          points,
          counts,
          fit?.preview ? undefined : curveFor(traces, fit),
        );
      });
    },
    dispose() {
      stop(new Error("Plot bridge closed"));
    },
  };
}
