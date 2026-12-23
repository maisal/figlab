import type { TableArray, TableEdit, TableKey } from "./table-data";
import type { SourceBinding } from "./source";
import type { FitRequest, FitResult } from "./fit";
import type { Hit, HoverQuery } from "./hover";
import type { Graph, GraphOperation, Trace } from "./graph";
import type { FunctionEntry, NameIndex } from "./language-messages";
import type { Column, Selection } from "./selection";

export const maxFileSize = 500_000_000;

export type Overrides = {
  encoding?: "utf8" | "shift_jis";
  sep?: "comma" | "whitespace" | "semicolon" | "tab";
  skip?: number;
  header?: number;
  decimal?: "point" | "comma";
  comment?: string;
  missing?: string[];
  names?: string[];
};

export type ImportSample = {
  summary: string;
  columns: Column[];
  partial: boolean;
  cells: ArrayBuffer;
};

export type PlotInfo = {
  readOnly?: boolean;
  columns: Column[];
  selection: Selection;
  summary: string;
};

export type ProjectInfo = {
  paths?: string[];
  revision: number;
  recovery: boolean;
  sources: string[];
  graphs: number;
  functions: FunctionEntry[];
  plot?: PlotInfo & { graph: Graph };
};

export type ProjectAction =
  | { action: "open"; dir: FileSystemDirectoryHandle }
  | {
      action: "save";
      dir: FileSystemDirectoryHandle;
      graph?: Graph;
      commands?: string;
    }
  | { action: "bind"; dir: FileSystemDirectoryHandle; name: string };

export type TableRange = {
  row: number;
  rows: number;
  column: number;
  columns: number;
};
export type Cells = { cells: ArrayBuffer };

export type Lines = { points: ArrayBuffer; counts: number[] };

export type Target = {
  xRange?: [number, number];
  logX?: boolean;
  logY?: boolean;
} & ({ kind: "screen"; columns: number } | { kind: "svg"; widthPt: number });

export type HoverPaths = [Trace["x"], Trace["y"]][];
export type EditorSnapshot = {
  connected: string[];
  history: string;
  index: NameIndex;
  procedures: Record<string, string>;
};
export type Checkpoint = { id: number; bytes: number };
export type CommandReply = {
  quickColumns?: Column[];
  checkpoint?: Checkpoint;
  bytes?: number;
  sources?: string[];
  summary?: string;
  editor?: EditorSnapshot;
  refreshed?: Graph;
  operation?: GraphOperation;
  log?: string[];
  export?: string;
  paths?: string[];
  history?: string;
  curve?: Float64Array;
  arrays?: TableArray[];
  quickTable?: boolean;
  columns?: Column[];
  recorded?: string;
};

export type Request =
  | {
      kind: "command";
      id: number;
      graph?: Graph;
      action:
        | { type: "run"; text: string }
        | { type: "history"; text: string }
        | { type: "editor"; text: string }
        | { type: "arrays" }
        | { type: "edit"; edit: TableEdit; historyBytes?: number }
        | { type: "checkpoint"; fitY?: string }
        | { type: "restore"; id: number }
        | { type: "forget"; ids: number[] }
        | { type: "undoSize" }
        | { type: "plot"; selection?: Selection }
        | { type: "overlay"; path: string };
    }
  | {
      kind: "import";
      id: number;
      command: string;
      graph?: Graph;
      sources: [string, SourceBinding][];
    }
  | { kind: "project"; id: number; project: ProjectAction }
  | { kind: "functions"; id: number; files: { name: string; file: Blob }[] }
  | { kind: "fit"; id: number; options: FitRequest }
  | { kind: "hover"; id: number; paths: HoverPaths; options: HoverQuery }
  | { kind: "cells"; id: number; range: TableRange }
  | {
      kind: "arrayCells";
      id: number;
      columns: TableKey[];
      row: number;
      rows: number;
    }
  | {
      kind: "open";
      capture?: boolean;
      correction?: { previous: string; fresh: string; graph: Graph };
      id: number;
      file: File;
      overrides?: Overrides;
      histogram?: boolean;
    }
  | {
      kind: "preview";
      id: number;
      file: File;
      overrides?: Overrides;
      histogram?: boolean;
    }
  | { kind: "inspect"; id: number; file: File; overrides: Overrides }
  | { kind: "select"; id: number; selection: Selection }
  | {
      kind: "points";
      id: number;
      paths: [Trace["x"], Trace["y"]][];
      target: Target;
    };

export type Applied = {
  kind: "applied";
  id: number;
  step: number;
  error?: string;
};
export type MainMessage = Request | Applied | { kind: "cancel"; id: number };

export type WorkerMessage =
  | { kind: "command"; id: number; reply: CommandReply }
  | { kind: "imported"; id: number; paths: string[] }
  | { kind: "project"; id: number; project: ProjectInfo }
  | { kind: "functions"; id: number; functions: FunctionEntry[] }
  | { kind: "fit"; id: number; fit: FitResult }
  | { kind: "hover"; id: number; hits: Hit[] }
  | { kind: "apply"; id: number; step: number; operation: GraphOperation }
  | ({ kind: "inspected"; id: number } & ImportSample)
  | { kind: "opened"; id: number; info: PlotInfo }
  | ({ kind: "cells"; id: number } & Cells)
  | ({ kind: "points"; id: number } & Lines)
  | ({ kind: "preview"; id: number; rows: number } & Lines)
  | { kind: "failed"; id: number; error: string };
