import type { GraphOperation, Trace } from "./graph";
import type { Column, Selection } from "./selection";

export type PlotInfo = {
  columns: Column[];
  selection: Selection;
  summary: string;
};

export type TableRange = {
  row: number;
  rows: number;
  column: number;
  columns: number;
};
export type Cells = { cells: ArrayBuffer };

export type Lines = { points: ArrayBuffer; counts: number[] };

export type Target =
  { kind: "screen"; columns: number } | { kind: "svg"; widthPt: number };

export type Request =
  | { kind: "open"; id: number; file: File }
  | { kind: "cells"; id: number; range: TableRange }
  | { kind: "preview"; id: number; file: File }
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
  | { kind: "apply"; id: number; step: number; operation: GraphOperation }
  | { kind: "opened"; id: number; info: PlotInfo }
  | ({ kind: "cells"; id: number } & Cells)
  | ({ kind: "points"; id: number } & Lines)
  | ({ kind: "preview"; id: number; rows: number } & Lines)
  | { kind: "failed"; id: number; error: string };
