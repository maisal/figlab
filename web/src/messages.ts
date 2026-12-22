import type { GraphOperation, Trace } from "./graph";

export type Target =
  { kind: "screen"; columns: number } | { kind: "svg"; widthPt: number };

export type Request =
  | { kind: "open"; id: number; file: File }
  | {
      kind: "points";
      id: number;
      x: Trace["x"];
      y: Trace["y"];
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
  | { kind: "opened"; id: number }
  | { kind: "points"; id: number; points: ArrayBuffer }
  | { kind: "failed"; id: number; error: string };
