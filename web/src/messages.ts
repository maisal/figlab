import type { GraphOperation, Trace } from "./graph";
import type { Column, Selection } from "./selection";

export type PlotInfo = {
  columns: Column[];
  selection: Selection;
  summary: string;
};

export type Lines = { points: ArrayBuffer; counts: number[] };

export type Target =
  { kind: "screen"; columns: number } | { kind: "svg"; widthPt: number };

export type Request =
  | { kind: "open"; id: number; file: File }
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
export type MainMessage = Request | Applied;

export type WorkerMessage =
  | { kind: "apply"; id: number; step: number; operation: GraphOperation }
  | { kind: "opened"; id: number; info: PlotInfo }
  | ({ kind: "points"; id: number } & Lines)
  | { kind: "failed"; id: number; error: string };
