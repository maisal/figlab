import { Sources, replayLoad } from "./source";
import {
  FunctionSession,
  FunctionFiles,
  type Samples,
} from "../wasm/compute.js";
import type { Graph } from "./graph";
import type { Column, Selection } from "./selection";
import type { FunctionEntry } from "./language-messages";
import type { Overrides, ProjectInfo } from "./messages";
import { reader, snapshot, Stage, type Snapshot } from "./project-files";

// The startup and project modules expose the same plotting methods.
export type PlotSamples = Pick<Samples, keyof Samples>;
type Summary = {
  columns: Column[];
  folder: string;
  graph?: Graph;
  graphs: number;
  sources: string[];
  files: Record<string, number>;
};

function selectionFor(
  graph: Graph,
  folder: string,
  columns: Column[],
): Selection {
  const local = (path: string) =>
    path.slice(0, path.lastIndexOf(".")) === folder
      ? path.slice(folder.length + 1)
      : path;
  const bars = graph.axes.bars;
  const first = graph.traces[0];
  if (!first) throw new Error("No trace selected");
  const x = local(first.x);
  return {
    x,
    y:
      bars?.kind === "histogram" || bars?.kind === "count"
        ? []
        : graph.traces.map((t) => local(t.y)),
    bars: bars?.kind,
    order: bars && "labels" in bars ? bars.labels : undefined,
    bins: bars?.kind === "histogram" ? bars.bins : undefined,
    elapsed:
      columns.some((c) => c.name === x && c.type === "datetime") &&
      graph.axes.xTimeOrigin === undefined,
  };
}

// A save records the final Quick Plot selection. The full action recorder
// (including fit, export and undo) is separate from snapshot persistence.
function graphCommands(
  graph: Graph,
  replace: boolean,
  order?: Selection["order"],
) {
  const { id, axes, size } = graph;
  const bars = axes.bars;
  const lines = [
    "graph " +
      id +
      " width=" +
      size.plotWidth +
      " height=" +
      size.plotHeight +
      (replace ? " replace=true" : ""),
  ];
  for (const trace of graph.traces) {
    const single = bars?.kind === "count" || bars?.kind === "histogram";
    lines.push(
      "plot " +
        id +
        " " +
        (single ? trace.x : trace.y + " vs " + trace.x) +
        " as=" +
        JSON.stringify(trace.id) +
        (bars ? " style=bars" : "") +
        " color=" +
        trace.style.color +
        (bars ? " barmode=" + bars.kind : "") +
        (bars?.kind === "histogram" ? " bins=" + String(bars.bins) : ""),
    );
  }
  if (bars && "labels" in bars) {
    const labels = bars.labels.map((s) => {
      const quoted = s.replaceAll('"', '""');
      if (!/[\r\n]/.test(s)) return '"' + quoted + '"';
      const cell = quoted
        .replaceAll("\\", "\\\\")
        .replaceAll("\r", "\\r")
        .replaceAll("\n", "\\n")
        .replaceAll("\t", "\\t");
      return 'textcells(["' + cell + '"])[0]';
    });
    const value =
      typeof order === "string" ? order : "[" + labels.join(", ") + "]";
    lines.push("axis " + id + " bottom order=" + value);
  }
  if (axes.left.label === "value")
    lines.push("axis " + id + ' left label="value"');
  if (
    axes.xTimeOrigin !== undefined ||
    axes.bottom.label.endsWith("(elapsed s)")
  )
    lines.push(
      "axis " +
        id +
        " bottom time=" +
        (axes.xTimeOrigin === undefined ? "elapsed" : "calendar"),
    );
  const limits = (range: "auto" | [number, number]) =>
    range === "auto" ? range : range.join("..");
  const hidden = graph.traces
    .filter((t) => t.visible === false)
    .map((t) => t.id);
  if (
    axes.left.range !== "auto" ||
    axes.bottom.scale !== "linear" ||
    axes.left.scale !== "linear" ||
    hidden.length
  )
    lines.push(
      "axis " +
        id +
        " both xscale=" +
        axes.bottom.scale +
        " yscale=" +
        axes.left.scale +
        " xlimits=" +
        limits(axes.bottom.range) +
        " ylimits=" +
        limits(axes.left.range) +
        " hidden=" +
        JSON.stringify(hidden),
    );
  return lines.join("\n") + "\n";
}

export class ProjectSession {
  private disk?: Snapshot;
  private original?: string;
  private additions = "";
  order?: Selection["order"];

  record(command: string, sources: string[]) {
    this.additions += command.trimEnd() + "\n";
    this.info = { ...this.info, sources };
  }
  private files: Record<string, number> = {};
  readonly sources = new Sources();
  input?: { file: File; overrides?: Overrides };
  private dropped?: {
    fileName: string;
    columns: Column[];
    overrides?: Overrides;
  };
  private info: ProjectInfo = {
    revision: 0,
    recovery: false,
    sources: ["raw"],
    graphs: 1,
    functions: [],
  };

  static drop(file: File, columns: Column[], overrides?: Overrides) {
    const project = new ProjectSession();
    project.sources.drop(file);
    project.input = { file, overrides };
    project.dropped = { fileName: file.name, columns, overrides };
    project.files = { [file.name]: file.lastModified };
    return project;
  }

  prepare(samples: PlotSamples, graph: Graph | undefined, budget: number) {
    if (graph?.axes.bars && this.dropped) {
      const selection = selectionFor(graph, "root", this.dropped.columns);
      samples.set_bars(samples.prepare_bars(JSON.stringify(selection), budget));
    }
    this.input = undefined;
  }

  static async open(dir: FileSystemDirectoryHandle, budget: number) {
    const project = new ProjectSession();
    const disk = await snapshot(dir);
    const backend = await import("../wasm/projects.js");
    await backend.default();
    const samples = backend.Samples.open_project(
      reader(disk),
      dir.name,
      budget,
    );
    const functions = new FunctionSession();
    try {
      const staged = new FunctionFiles();
      let entries: FunctionEntry[];
      try {
        for (const [path, file] of disk.files) {
          if (path.startsWith("procedures/"))
            staged.add(file.name, new Uint8Array(await file.arrayBuffer()));
        }
        entries = JSON.parse(functions.replace(staged)) as FunctionEntry[];
      } finally {
        staged.free();
      }
      const { columns, graph, graphs, folder, sources, files } = JSON.parse(
        samples.summary(),
      ) as Summary;
      const table = {
        samples,
        columns,
        name: dir.name,
        summary: "Project · " + folder,
      };
      const info: ProjectInfo = {
        revision: disk.revision,
        recovery: disk.recovery,
        sources,
        graphs,
        functions: entries,
      };
      if (graph?.traces.length) {
        const selection = selectionFor(graph, folder, columns);
        if (selection.bars)
          samples.set_bars(
            samples.prepare_bars(
              JSON.stringify({ ...selection, restore: true }),
              // The incoming procedures and the old project are both live.
              Math.max(
                0,
                budget - (2_000_000_000 - functions.procedure_budget()),
              ),
            ),
          );
        // A project graph may span several folders, X axes or tables.
        // Only offer table-based edits for one unambiguous local selection.
        const names = new Set(columns.map((c) => c.name));
        const compatible =
          names.has(selection.x) &&
          new Set(selection.y).size === selection.y.length &&
          selection.y.every((name) => names.has(name)) &&
          graph.traces.every((trace) => trace.x === folder + "." + selection.x);
        info.plot = {
          columns,
          summary: table.summary,
          graph,
          selection,
          readOnly: !compatible,
        };
      }
      project.disk = disk;
      project.info = info;
      project.original = JSON.stringify(graph ?? undefined);
      project.files = files;
      return { project, table, functions, info };
    } catch (error) {
      samples.free();
      functions.free();
      throw error;
    }
  }

  async bind(name: string, dir: FileSystemDirectoryHandle) {
    if (!this.info.sources.includes(name))
      throw new Error("Unknown project source");
    if (name === "raw")
      for (const [file, modified] of Object.entries(this.files)) {
        const input = await (await dir.getFileHandle(file)).getFile();
        if (input.lastModified !== modified)
          throw new Error(
            "Source file changed: " + file + ". Saved arrays kept.",
          );
      }
    await this.sources.bind(name, dir);
    return this.info;
  }

  async save(
    dir: FileSystemDirectoryHandle,
    samples: PlotSamples,
    graph?: Graph,
  ) {
    const previous =
      this.disk && (await dir.isSameEntry(this.disk.dir))
        ? this.disk
        : undefined;
    const stage = new Stage(this.additions ? undefined : previous);
    const revision = BigInt(previous?.revision ?? 0) + 1n;
    const changed = graph && JSON.stringify(graph) !== this.original;
    const { dropped } = this;
    let commands = "";
    if (dropped) {
      commands =
        "source raw\n" +
        replayLoad(
          dropped.fileName,
          "raw",
          "root",
          dropped.columns,
          dropped.overrides,
        ) +
        "\n";
    }
    commands += this.additions;
    if (changed) commands += graphCommands(graph, !!this.original, this.order);
    const backend = await import("../wasm/projects.js");
    if (!(samples instanceof backend.Samples))
      throw new Error("Project is not ready");
    const pending = samples.stage_project(
      stage,
      revision,
      BigInt(Date.now()),
      changed ? JSON.stringify(graph) : undefined,
      commands || undefined,
      !!dropped,
    );
    let disk: Snapshot;
    try {
      disk = await navigator.locks.request("figlab-project-save", () =>
        stage.save(dir, previous),
      );
    } catch (error) {
      pending.free();
      throw error;
    }
    samples.accept_save(pending);
    this.dropped = undefined;
    this.additions = "";
    this.original = JSON.stringify(graph);
    this.disk = disk;
    this.info = {
      ...this.info,
      revision: disk.revision,
      recovery: disk.recovery,
    };
    return this.info;
  }
}
