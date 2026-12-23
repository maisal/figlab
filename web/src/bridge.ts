import {
  UndoStack,
  undoBudget,
  type Availability,
  type Direction,
} from "./undo";
import type { Checkpoint } from "./messages";
import type { TableArray, TableEdit, TableKey } from "./table-data";
import { replayLoad, type Sources } from "./source";
import { Recording, graphCommands, viewCommand, binding } from "./recording";
import type { FitRequest, FitResult } from "./fit";
import type { Hit, HoverQuery } from "./hover";
import init, { Renderer, apply_operation, plot_width } from "../wasm/render.js";
import { applyViewOperation, definedView } from "./view";
import type { Bounds } from "./navigation";
import type { Graph, GraphOperation } from "./graph";
import type { FunctionEntry } from "./language-messages";
import type { Selection } from "./selection";
import type {
  CommandReply,
  EditorSnapshot,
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
export type TableResult = {
  arrays: TableArray[];
  columns: PlotInfo["columns"];
  graph?: Graph;
};
export type RestoredPlot = {
  file?: File;
  graph?: Graph;
  info?: PlotInfo;
  overrides?: Overrides;
  sources?: string[];
};
export interface PlotBridge {
  undoStatus(): Availability;
  travel(direction: Direction): Promise<RestoredPlot>;
  history(): Promise<string>;
  editor(): Promise<EditorSnapshot>;
  runCommand(
    text: string,
    sources?: Pick<Sources, "entries">,
  ): Promise<{
    graph?: Graph;
    changed?: boolean;
    quickColumns?: PlotInfo["columns"];
    warning?: string;
    log: string[];
    file?: string;
    svg?: string;
  }>;
  clearFit(): Promise<Graph | undefined>;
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
  tableArrays(): Promise<TableArray[]>;
  tableCells(
    columns: TableKey[],
    row: number,
    rows: number,
  ): Promise<TableCells>;
  editTable(edit: TableEdit): Promise<TableResult>;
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
  svg(fit?: FitResult | null, write?: (svg: string) => void): Promise<string>;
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
  let recording = new Recording();
  let accepted: FitResult | undefined;
  let dropped: File | undefined;
  let folder = "root";
  let info: PlotInfo | undefined;
  let settings: Overrides | undefined;
  function capture() {
    return {
      graph,
      info,
      folder,
      accepted,
      settings,
      recording: recording.fork(),
      hiddenChart: !!graph && plotChanged,
    };
  }
  const steps = new UndoStack<ReturnType<typeof capture>>();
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
    task: () => Promise<T> | T,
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
      | { reply: CommandReply }
      | { project: ProjectInfo }
    >((resolve, reject) => {
      options?.signal.throwIfAborted();
      options?.signal.addEventListener("abort", cancel, { once: true });
      pending = reject;
      // A fresh graph model belongs to this drop until the worker commits.
      let model =
        message.kind === "command" &&
        message.action.type === "plot" &&
        message.graph
          ? JSON.stringify([message.graph])
          : "[]";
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
        else if (data.kind === "command") {
          if (message.kind === "command" && message.action.type === "plot") {
            [data.reply.refreshed] = JSON.parse(model) as Graph[];
          }
          resolve(data);
        } else if (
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
      if (
        message.kind === "open" &&
        message.file === dropped &&
        message.overrides &&
        graph
      ) {
        await materialize();
        message.correction = {
          previous: folder,
          fresh: recording.free("scan"),
          graph,
        };
      }
      const prior = capture();
      const correcting = message.kind === "open" && !!message.correction;
      const token = correcting ? await checkpoint() : undefined;
      const result = await attempt(token, () => request(message, options));
      if (!("graph" in result)) throw new Error("Missing graph");
      const replace = message.kind === "select" || !!message.correction;
      if (message.kind === "open") {
        if (!replace) {
          steps.reset();
          recording = new Recording();
          recording.add("source raw");
        }
        dropped = message.file;
        settings = message.overrides;
        const x = result.graph.traces[0]?.x ?? "root.x";
        folder = x.slice(0, x.lastIndexOf("."));
        recording.reserve(result.columns.map((c) => folder + "." + c.name));
        try {
          recording.add(
            replayLoad(
              message.file.name,
              "raw",
              folder,
              result.columns,
              message.overrides,
              message.correction?.previous === folder,
            ),
          );
          if (message.correction && message.correction.previous !== folder)
            recording.add("cd " + folder);
        } catch (error) {
          // Unsupported file names still work for a one-off Quick Plot.
          recording.block(error);
        }
      }
      recording.add(
        graphCommands(result.graph, replace, result.selection.order),
      );
      accepted = undefined;
      graph = result.graph;
      info = {
        columns: result.columns,
        summary: result.summary,
        selection: result.selection,
      };
      if (replace) await commit(prior, token);
      checkCalendar = false;
      plotChanged = false;
      return { ...result, graph: structuredClone(graph) };
    }, message.kind);
  }

  type Action = Extract<Request, { kind: "command" }>["action"];
  async function command(action: Action, source = graph) {
    const data = await request({
      kind: "command",
      id: ++counter,
      graph: source,
      action,
    });
    if (!("reply" in data)) throw new Error("Missing command reply");
    return data.reply;
  }

  type Before = ReturnType<typeof capture>;

  async function forget(ids: number[]) {
    if (ids.length) await command({ type: "forget", ids });
  }

  async function checkpoint(fitY?: string) {
    return (await command({ type: "checkpoint", fitY })).checkpoint ?? null;
  }

  async function attempt<T>(
    data: Checkpoint | null | undefined,
    action: () => Promise<T>,
  ) {
    try {
      return await action();
    } catch (error) {
      if (data) await forget([data.id]);
      throw error;
    }
  }

  async function commit(prior: Before, data?: Checkpoint | null) {
    if (data) {
      const { bytes } = await command({ type: "undoSize" });
      data.bytes = Math.max(data.bytes, bytes ?? Infinity);
      if (data.bytes > undoBudget) {
        await forget([data.id]);
        data = null;
      }
    }
    await forget(steps.push(prior, data));
  }

  async function travel(direction: Direction) {
    // A redo must find the fit folder referenced by its overlay, even
    // when Undo was the first action after accepting a fit.
    if (steps.swapsData(direction)) await materialize();
    const current = capture();
    let restored: CommandReply = {};
    let next: Graph | undefined;
    const target = await steps.move(direction, current, async (prior, data) => {
      // Graph models stay on the main thread. Apply the inverse through
      // Rust before swapping any worker buffers.
      if (prior.graph) {
        next = applyTo(graph, {
          kind: "createGraph",
          graph: prior.graph,
          replace: true,
        });
      } else if (graph) {
        apply_operation(
          JSON.stringify([graph]),
          JSON.stringify({ kind: "removeGraph", graph: graph.id }),
        );
      }
      if (data) {
        const result = await request({
          kind: "command",
          id: ++counter,
          action: { type: "restore", id: data.id },
          // A command can break X ordering or remove every category. Keep the model
          // for later repairs without rebuilding a chart we cannot show.
          graph: prior.hiddenChart ? undefined : next,
        });
        if (!("reply" in result)) throw new Error("Missing restore response");
        restored = result.reply;
        next = restored.refreshed ?? next;
      } else if (next?.axes.bars || graph?.axes.bars) {
        const result = await request({
          kind: "command",
          id: ++counter,
          action: {
            type: "plot",
            selection: prior.hiddenChart ? undefined : prior.info?.selection,
          },
          graph: prior.hiddenChart ? undefined : next,
        });
        if (!("reply" in result)) throw new Error("Missing plot response");
        next = result.reply.refreshed ?? next;
      }
    });
    if (!restored.checkpoint) target.recording.shareData(current.recording);
    graph = next;
    recording = target.recording;
    recording.saved();
    settings = target.settings;
    accepted = target.accepted;
    folder = target.folder;
    info = target.info;
    if (info && restored.columns)
      info = {
        ...info,
        columns: restored.columns,
        summary: restored.summary ?? info.summary,
      };
    plotChanged = target.hiddenChart;
    checkCalendar = true;
    return {
      ...structuredClone({
        graph: target.hiddenChart ? undefined : graph,
        info,
        overrides: settings,
        sources: restored.sources,
      }),
      // Corrections identify the original drop by File identity.
      file: dropped,
    };
  }

  async function materialize() {
    for (const entry of recording.pending()) {
      if (entry.fit) {
        await command({ type: "run", text: entry.fit.command });
        recording.materialized(entry.sequence);
      }
    }
  }

  async function importOne(
    text: string,
    sources: Pick<Sources, "entries">,
    signal?: AbortSignal,
  ) {
    signal?.throwIfAborted();
    await materialize();
    const prior = capture();
    const token = await checkpoint();
    const data = await attempt(token, () =>
      request(
        {
          kind: "import",
          id: ++counter,
          command: text,
          graph,
          sources: [...sources.entries()],
        },
        signal && { signal },
      ),
    );
    if (!("paths" in data)) throw new Error("Missing import index");
    recording.reserve(data.paths);
    recording.add(text);
    await commit(prior, token);
    plotChanged = !!graph;
    await commandGraph();
    checkCalendar = true;
    return data.paths;
  }

  function applyTo(current: Graph | undefined, operation: GraphOperation) {
    const model = apply_operation(
      JSON.stringify(current ? [current] : []),
      JSON.stringify(operation),
    );
    const graphs = JSON.parse(model) as Graph[];
    if (graphs.length !== 1 || !graphs[0])
      throw new Error("E5011: the plot panel displays one graph");
    return graphs[0];
  }

  function overlay(current: Graph, id: string, path?: string) {
    const trace = current.traces.find((t) => t.id === id);
    if (!trace) throw new Error("Missing fit series");
    const updated = { ...trace, overlay: path };
    return applyTo(current, {
      kind: "addTrace",
      graph: current.id,
      trace: updated,
      replace: true,
    });
  }

  let plotChanged = false;
  let checkCalendar = false;
  async function refreshPlot() {
    if (!plotChanged || !graph) return;
    graph = (await command({ type: "plot" }, graph)).refreshed ?? graph;
    const bars = graph.axes.bars;
    if (info && bars && "labels" in bars && Array.isArray(info.selection.order))
      info = { ...info, selection: { ...info.selection, order: bars.labels } };
    plotChanged = false;
  }
  // Data edits have already committed when the chart is recomputed. A
  // failure hides the stale plot but leaves a later repair command possible.
  async function commandGraph() {
    try {
      await refreshPlot();
      return { graph: structuredClone(graph) };
    } catch (error) {
      return {
        warning:
          "Cannot update the plot. " +
          (error instanceof Error ? error.message : String(error)),
      };
    }
  }
  async function curve(traces: Graph["traces"], shown?: FitResult | null) {
    if (shown) return curveFor(traces, shown);
    const curves: Float64Array[] = [];
    for (const trace of traces) {
      if (!trace.overlay) continue;
      const line =
        accepted && trace.id === accepted.series
          ? curveFor(traces, accepted)
          : (await command({ type: "overlay", path: trace.overlay })).curve;
      if (!line || line.length !== 2050) throw new Error("Invalid fit overlay");
      curves.push(line);
    }
    if (!curves.length) return;
    if (curves.length === 1) return curves[0];
    const packed = new Float64Array(curves.length * 2050);
    curves.forEach((line, i) => {
      packed.set(line, i * 2050);
    });
    return packed;
  }

  async function exportGraph(fit?: FitResult | null) {
    if (!graph) throw new Error("No file is open");
    await refreshPlot();
    if (checkCalendar && graph.axes.xTimeOrigin !== undefined) {
      await command({
        type: "run",
        text: "export " + graph.id + ' "check.svg"',
      });
      checkCalendar = false;
    }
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
      fit?.preview ? undefined : await curve(traces, fit),
    );
  }

  return {
    undoStatus: () => steps.status(),
    travel: (direction) => schedule(() => travel(direction)),
    history() {
      return schedule(
        async () =>
          (await command({ type: "history", text: recording.text() }))
            .history ?? "",
      );
    },
    editor() {
      return schedule(async () => {
        await materialize();
        const { editor } = await command({
          type: "editor",
          text: recording.text(),
        });
        if (!editor) throw new Error("Missing editor metadata");
        editor.index.graphs = graph
          ? { [graph.id]: graph.traces.map((t) => t.id) }
          : {};
        return editor;
      });
    },
    runCommand(text, sources = new Map()) {
      return schedule(async () => {
        if (/^(?:\s|\/\/[^\n]*\n)*(?:source|load)\b/.test(text)) {
          await importOne(text, sources);
          return { log: [], changed: true, ...(await commandGraph()) };
        }
        await materialize();
        const prior = capture();
        // A graph operation needs only its inverse model. Commands that
        // can change data get a private worker snapshot before execution.
        const readsOrGraph =
          /^(?:\s|\/\/[^\n]*\n)*(?:graph|plot|axis|style|unplot|export|help)\b/.test(
            text,
          );
        const token = readsOrGraph ? undefined : await checkpoint();
        const reply = await attempt(token, () =>
          command({ type: "run", text }),
        );
        if (reply.paths) {
          recording.reserve(reply.paths);
          plotChanged = true;
          checkCalendar = true;
          accepted = undefined;
        }
        if (reply.quickColumns && info)
          info = reply.quickColumns.length
            ? { ...info, columns: reply.quickColumns }
            : undefined;
        if (reply.operation) {
          const next = applyTo(graph, reply.operation);
          graph =
            graph?.axes.bars || next.axes.bars
              ? ((await command({ type: "plot" }, next)).refreshed ?? next)
              : next;
          accepted = undefined;
          const old = prior.graph?.traces;
          plotChanged = prior.hiddenChart && !next.axes.bars;
          if (
            !old ||
            graph.traces.length !== old.length ||
            graph.traces.some(
              (trace, i) => trace.x !== old[i]?.x || trace.y !== old[i].y,
            )
          )
            info = undefined;
        }
        if (!reply.paths && token) await forget([token.id]);
        const file = reply.export;
        const svg = file ? await exportGraph() : undefined;
        const summaries =
          reply.log?.filter(
            (line) => line.startsWith("// ") && line.includes("chisq="),
          ) ?? [];
        recording.add([text, ...summaries].join("\n"));
        if (reply.paths || reply.operation)
          await commit(prior, reply.paths ? token : undefined);
        else await forget(steps.branch());
        return {
          ...(await commandGraph()),
          quickColumns: reply.quickColumns,
          changed: !!reply.paths || !!reply.operation,
          log: reply.log ?? [],
          file,
          svg,
        };
      });
    },
    clearFit() {
      return schedule(async () => {
        if (!graph) return;
        if (!graph.traces.some((t) => t.overlay)) return structuredClone(graph);
        const prior = capture();
        for (const trace of graph.traces) {
          if (trace.overlay) {
            graph = overlay(graph, trace.id);
            recording.add(binding(graph, trace));
          }
        }
        accepted = undefined;
        await commit(prior);
        return structuredClone(graph);
      });
    },
    runImport(text, sources, signal) {
      return schedule(() => importOne(text, sources, signal), "import");
    },
    project(action) {
      return schedule(
        async () => {
          if (action.action === "save") {
            await materialize();
            await refreshPlot();
          }
          const project =
            action.action === "save"
              ? { ...action, graph, commands: recording.text() }
              : action;
          const result = await request({
            kind: "project",
            id: ++counter,
            project,
          });
          if (!("project" in result)) throw new Error("Missing project");
          if (action.action === "open") {
            steps.reset();
            settings = undefined;
            info = result.project.plot;
            recording = new Recording();
            recording.reserve(result.project.paths ?? []);
            graph = structuredClone(result.project.plot?.graph);
            accepted = undefined;
            dropped = undefined;
            plotChanged = false;
            checkCalendar = false;
          } else if (action.action === "save") recording.saved();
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
        const trace = graph?.traces.find(
          (t) => t.y.endsWith("." + options.y) && t.x.endsWith("." + options.x),
        );
        const inputs = trace
          ? {
              ...options,
              x: trace.x,
              y: trace.y,
              sigma:
                options.sigma &&
                trace.y.slice(0, trace.y.lastIndexOf(".") + 1) + options.sigma,
            }
          : options;
        const data = await request({
          kind: "fit",
          id: ++counter,
          options: inputs,
        });
        if (!("fit" in data)) throw new Error("Missing fit result");
        signal.throwIfAborted();
        if (graph && trace && !options.preview) {
          const key = graph.id + "." + trace.id;
          const replacing = recording.coalesces(key);
          if (!replacing) await materialize();
          const prior = capture();
          const plan = recording.planFit(graph, trace, options, data.fit);
          let next: Graph = graph;
          for (const t of graph.traces)
            if (t.id !== trace.id && t.overlay) next = overlay(next, t.id);
          next = overlay(next, trace.id, plan.path);
          const token = replacing ? undefined : await checkpoint(trace.y);
          if (signal.aborted) {
            if (token) await forget([token.id]);
            signal.throwIfAborted();
          }
          graph = next;
          plan.commit();
          accepted = { ...data.fit, series: trace.id };
          if (!replacing) await commit(prior, token);
        }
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
    tableArrays() {
      return schedule(async () => {
        let reply = await command({ type: "arrays" });
        // A fresh drop has no fit folders yet. Keep the quick path until
        // the first edit, command or save needs the full project.
        if (!reply.quickTable && recording.pending().length) {
          await materialize();
          reply = await command({ type: "arrays" });
        }
        if (!reply.arrays) throw new Error("Missing array index");
        return reply.arrays;
      });
    },
    tableCells(columns, row, rows) {
      return schedule(async () => {
        const data = await request({
          kind: "arrayCells",
          id: ++counter,
          columns,
          row,
          rows,
        });
        if (!("cells" in data)) throw new Error("Missing cells");
        return JSON.parse(new TextDecoder().decode(data.cells)) as TableCells;
      });
    },
    editTable(edit) {
      return schedule(async () => {
        await materialize();
        const prior = capture();
        const historyBytes = new TextEncoder().encode(
          recording.text(),
        ).byteLength;
        const token = await checkpoint();
        const { arrays, columns, paths, operation, recorded } = await attempt(
          token,
          () =>
            command({
              type: "edit",
              edit,
              historyBytes,
            }),
        );
        if (!arrays || !columns || !recorded || !paths)
          throw new Error("Missing table result");
        if (operation) graph = applyTo(graph, operation);
        recording.reserve(paths);
        recording.add(recorded);
        if (info) {
          const bars = graph?.axes.bars;
          const selection =
            Array.isArray(info.selection.order) && bars && "labels" in bars
              ? { ...info.selection, order: bars.labels }
              : info.selection;
          info = { ...info, columns, selection };
        }
        await commit(prior, token);
        accepted = undefined;
        plotChanged = false;
        checkCalendar = true;
        return { graph: structuredClone(graph), columns, arrays };
      });
    },
    draw(widthPx, paint, view, fit) {
      return schedule(async () => {
        const columns = Math.ceil(widthPx);
        if (!(columns >= 1 && columns <= 0xffffffff))
          throw new Error("Invalid plot width");
        if (!graph) throw new Error("No file is open");
        await refreshPlot();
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
          await curve(traces, fit),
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
        const prior = capture();
        recording.add(viewCommand(updated));
        graph = updated;
        await commit(prior);
        return structuredClone(updated);
      });
    },
    svg(fit, write) {
      return schedule(async () => {
        if (!graph) throw new Error("No file is open");
        const result = await exportGraph(fit);
        write?.(result);
        const target = "export " + graph.id + ' "' + graph.id + '.svg"';
        // An initial-value preview exports the data alone. Restore the
        // accepted bindings after that one export on replay.
        const source = graph;
        const hide = fit?.preview ? graph.traces.filter((t) => t.overlay) : [];
        recording.add(
          [
            ...hide.map((t) => binding(source, t)),
            target,
            ...hide.map((t) => binding(source, t, t.overlay)),
          ].join("\n"),
        );
        await forget(steps.branch());
        return result;
      });
    },
    dispose() {
      stop(new Error("Plot bridge closed"));
    },
  };
}
