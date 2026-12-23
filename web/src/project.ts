import { Sources } from "./source";
import {
  FunctionSession,
  FunctionFiles,
  type Samples,
} from "../wasm/compute.js";
import type { Graph, GraphOperation } from "./graph";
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

export class ProjectSession {
  private disk?: Snapshot;
  private original?: string;
  private activeGraph?: string;
  private fresh = false;
  private changedData = false;

  changed(sources: string[]) {
    this.changedData = true;
    this.info = { ...this.info, sources };
  }

  private files: Record<string, number> = {};
  readonly sources = new Sources();
  input?: { file: File; overrides?: Overrides };
  private info: ProjectInfo = {
    revision: 0,
    recovery: false,
    sources: ["raw"],
    graphs: 1,
    functions: [],
  };

  static drop(file: File, overrides?: Overrides) {
    const project = new ProjectSession();
    project.sources.drop(file);
    project.input = { file, overrides };
    project.fresh = true;
    project.files = { [file.name]: file.lastModified };
    return project;
  }

  prepare(samples: PlotSamples, graph: Graph | undefined, budget: number) {
    if (graph?.axes.bars && this.input) {
      const { columns } = JSON.parse(samples.summary()) as Summary;
      const selection = selectionFor(graph, "root", columns);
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
      const {
        columns,
        graph: savedGraph,
        graphs,
        folder,
        sources,
        files,
      } = JSON.parse(samples.summary()) as Summary;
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
        paths: samples.root_paths(),
      };
      if (savedGraph?.traces.length) {
        let graph = savedGraph;
        // Rust builds the restored model from the current columns. Keep
        // the original on disk until the user chooses to save.
        if (graph.axes.bars) {
          const pending = samples.prepare_graph_bars(
            JSON.stringify(graph),
            Math.max(
              0,
              budget - (2_000_000_000 - functions.procedure_budget()),
            ),
          );
          for (const json of pending.operations()) {
            const op = JSON.parse(json) as GraphOperation;
            if (op.kind === "createGraph") graph = op.graph;
          }
          samples.set_bars(pending);
        }
        const selection = selectionFor(graph, folder, columns);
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
      project.original = JSON.stringify(savedGraph ?? undefined);
      project.activeGraph = info.plot?.graph.id;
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
    commands: string,
    graph?: Graph,
  ) {
    const previous =
      this.disk && (await dir.isSameEntry(this.disk.dir))
        ? this.disk
        : undefined;
    // Undo can remove a graph saved during this session. The other
    // graphs in a loaded project still belong to that project.
    const removed =
      this.activeGraph !== graph?.id ? this.activeGraph : undefined;
    const stage = new Stage(this.changedData ? undefined : previous, removed);
    const revision = BigInt(previous?.revision ?? 0) + 1n;
    const changed = graph && JSON.stringify(graph) !== this.original;
    const backend = await import("../wasm/projects.js");
    if (!(samples instanceof backend.Samples))
      throw new Error("Project is not ready");
    const pending = samples.stage_project(
      stage,
      revision,
      BigInt(Date.now()),
      changed ? JSON.stringify(graph) : undefined,
      commands || undefined,
      this.fresh,
      removed,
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
    const graphs = samples.accept_save(pending, true);
    this.fresh = false;
    this.changedData = false;
    this.original = JSON.stringify(graph);
    this.activeGraph = graph?.id;
    this.disk = disk;
    this.info = {
      ...this.info,
      graphs,
      revision: disk.revision,
      recovery: disk.recovery,
    };
    return this.info;
  }
}
