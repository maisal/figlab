/** Graph messages exchanged with Rust (ADR 0016, spec/schema/graph.schema.json). */
export type Length = `${number}${"mm" | "cm" | "in" | "pt"}`;

type Axis<P extends "bottom" | "left"> = {
  position: P;
  scale: "linear" | "log";
  range: "auto" | [number, number];
  label: string;
};

export type Trace = {
  id: string;
  type: "xy";
  x: `root.${string}`;
  y: `root.${string}`;
  xAxis: "bottom";
  yAxis: "left";
  overlay?: string;
  visible?: boolean;
  style: {
    mode: "line" | "bars";
    color: `#${string}`;
    width: Length;
    dash: "solid";
  };
};

export type Bars =
  | { kind: "histogram"; bins: number; width: number }
  | { kind: "group" | "stack" | "count"; labels: string[] };

export type Graph = {
  id: string;
  size: { plotWidth: Length; plotHeight: Length; margins: "auto" };
  font: { family: "Arimo"; size: Length; tickSize: Length };
  axes: {
    bottom: Axis<"bottom">;
    left: Axis<"left">;
    xTimeOrigin?: number;
    bars?: Bars;
  };
  traces: Trace[];
};

export type GraphOperation =
  | { kind: "createGraph"; graph: Graph; replace: boolean }
  | { kind: "addTrace"; graph: string; trace: Trace; replace: boolean }
  | { kind: "removeGraph"; graph: string }
  | { kind: "removeTrace"; graph: string; trace: string };
