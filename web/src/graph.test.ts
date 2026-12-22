import { applyViewOperation, definedView, differs } from "./view";
import Ajv2020 from "ajv/dist/2020.js";
import { describe, expect, it } from "vitest";
import schema from "../../spec/schema/graph.schema.json";
import figure from "../../tests/graph/figure.json";
import invalid from "../../tests/graph/invalid.json";
import operations from "../../tests/graph/operations.json";
import type { Graph, GraphOperation } from "./graph";

const ajv = new Ajv2020({ strict: true });
const isGraph = ajv.compile<Graph>(schema);
const isOperation = ajv.compile<GraphOperation>({
  $ref: `${schema.$id}#/$defs/operation`,
});

describe("graph contract", () => {
  it("checks the stored graph and all four operations", () => {
    expect(isGraph(figure)).toBe(true);
    expect(operations.map((op) => isOperation(op))).toEqual([
      true,
      true,
      true,
      true,
    ]);
  });

  it("limits calendar origins to whole seconds in the supported years", () => {
    const valid = (xTimeOrigin: unknown) =>
      isGraph({
        ...figure,
        axes: { ...figure.axes, xTimeOrigin },
      });
    for (const seconds of [-62135596800, -1, 0, 253402300799])
      expect(valid(seconds)).toBe(true);
    for (const seconds of [null, "0", 0.01, -62135596801, 253402300800])
      expect(valid(seconds)).toBe(false);
  });

  it("saves a view through a graph replacement without losing hidden traces", () => {
    const graph = structuredClone(figure) as Graph;
    const view = {
      ...definedView(graph),
      hidden: ["signal"],
      logX: true,
      bounds: [-2, 1, 0, 50] as [number, number, number, number],
    };
    expect(differs(graph, view)).toBe(true);
    const op = applyViewOperation(graph, view);
    expect(isOperation(op)).toBe(true);
    if (op.kind !== "createGraph")
      throw new Error("Expected graph replacement");
    expect(op.replace).toBe(true);
    expect(op.graph.traces[0]?.visible).toBe(false);
    expect(differs(op.graph, view)).toBe(false);
    expect(definedView(op.graph)).toEqual(view);
    expect(graph).toEqual(figure);
    expect(
      isGraph({ ...op.graph, axes: { ...op.graph.axes, xTimeOrigin: 0 } }),
    ).toBe(false);
    expect(
      isGraph({
        ...op.graph,
        axes: { ...op.graph.axes, left: graph.axes.left },
      }),
    ).toBe(false);
  });

  it("checks bar settings and category labels", () => {
    const traces = figure.traces.map((t) => ({
      ...t,
      style: { ...t.style, mode: "bars" },
    }));
    const chart = { ...figure, traces };
    const accepts = (bars: unknown) =>
      isGraph({ ...chart, axes: { ...figure.axes, bars } });
    expect(accepts({ kind: "stack", labels: ["Ni", "Fe"] })).toBe(true);
    const bars = { kind: "count", labels: ["Ni", "Fe"] };
    const axes = { ...figure.axes, bars };
    expect(isGraph({ ...figure, axes })).toBe(false);
    expect(isGraph(chart)).toBe(false);
    expect(isGraph({ ...chart, axes: { ...axes, xTimeOrigin: 0 } })).toBe(
      false,
    );
    expect(
      isGraph({
        ...chart,
        axes: { ...axes, bottom: { ...axes.bottom, scale: "log" } },
      }),
    ).toBe(false);
    expect(
      isGraph({
        ...chart,
        axes: {
          ...axes,
          bottom: { ...axes.bottom, range: [0, 1] },
          left: { ...axes.left, range: [0, 1] },
        },
      }),
    ).toBe(false);
    const histogram = {
      ...figure.axes,
      bars: { kind: "histogram", bins: 3, width: 0.25 },
    };
    const two = [...traces, { ...traces[0], id: "second" }];
    expect(accepts(histogram.bars)).toBe(true);
    expect(isGraph({ ...chart, axes: histogram, traces: [] })).toBe(true);
    expect(isGraph({ ...chart, axes: histogram, traces: two })).toBe(false);
    expect(
      isGraph({
        ...chart,
        axes: { ...axes, bars: { ...bars, kind: "stack" } },
        traces: two,
      }),
    ).toBe(true);
    for (const bars of [
      null,
      { kind: "group", labels: ["A", "A"] },
      { kind: "count", labels: [] },
      { kind: "histogram", bins: 0, width: 1 },
      { kind: "histogram", bins: 1, width: -1 },
    ])
      expect(accepts(bars)).toBe(false);
  });
  it("accepts RGB line colors in settings and operations", () => {
    const [source] = figure.traces;
    if (!source) throw new Error("Missing fixture trace");
    const trace = {
      ...source,
      id: "reference",
      y: "root.reference",
      style: { ...source.style, color: "#1f77b4" },
    };
    expect(isGraph({ ...figure, traces: [source, trace] })).toBe(true);
    expect(isOperation({ ...operations[1], trace })).toBe(true);
  });

  it("matches TypeScript operations to Rust messages", () => {
    const graph: Graph = {
      id: "fig1",
      size: { plotWidth: "60mm", plotHeight: "45mm", margins: "auto" },
      font: { family: "Arimo", size: "9pt", tickSize: "8pt" },
      axes: {
        bottom: {
          position: "bottom",
          scale: "linear",
          range: "auto",
          label: "",
        },
        left: { position: "left", scale: "linear", range: "auto", label: "" },
      },
      traces: [],
    };
    const add: GraphOperation = {
      kind: "addTrace",
      graph: "fig1",
      trace: {
        id: "signal",
        type: "xy",
        x: "root.time",
        y: "root.signal",
        xAxis: "bottom",
        yAxis: "left",
        style: { mode: "line", color: "#000000", width: "1pt", dash: "solid" },
      },
      replace: false,
    };
    const messages: GraphOperation[] = [
      { kind: "createGraph", graph, replace: false },
      add,
      { kind: "removeTrace", graph: graph.id, trace: add.trace.id },
      { kind: "removeGraph", graph: graph.id },
    ];
    expect(messages).toEqual(operations);
  });

  it("rejects invalid fields and temporary UI state", () => {
    for (const patch of invalid.graph) {
      expect(isGraph({ ...figure, ...patch })).toBe(false);
    }
    for (const patch of invalid.trace) {
      const trace = { ...figure.traces[0], ...patch };
      expect(isGraph({ ...figure, traces: [trace] })).toBe(false);
      expect(isOperation({ ...operations[1], trace })).toBe(false);
    }
    for (const patch of invalid.operation) {
      expect(isOperation({ ...operations[1], ...patch })).toBe(false);
    }
  });
});
