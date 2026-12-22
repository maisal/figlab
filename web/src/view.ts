import type { View } from "./bridge";
import type { Graph, GraphOperation } from "./graph";

/** The graph stores both axes in plot coordinates, including log exponents. */
export function definedView({ axes, traces }: Graph): View {
  const x = axes.bottom.range;
  const y = axes.left.range;
  return {
    bounds: x === "auto" || y === "auto" ? null : [...x, ...y],
    logX: axes.bottom.scale === "log",
    logY: axes.left.scale === "log",
    hidden: traces.filter((t) => t.visible === false).map((t) => t.id),
  };
}

export function differs(graph: Graph, view: View) {
  const saved = definedView(graph);
  return (
    saved.logX !== view.logX ||
    saved.logY !== view.logY ||
    saved.hidden.length !== view.hidden.length ||
    saved.hidden.some((id) => !view.hidden.includes(id)) ||
    (saved.bounds === null) !== (view.bounds === null) ||
    !!saved.bounds?.some((n, i) => n !== view.bounds?.[i])
  );
}

/** One reversible replacement. No screen geometry or overlays enter the graph. */
export function applyViewOperation(graph: Graph, view: View): GraphOperation {
  const { bounds, hidden, logX, logY } = view;
  const { axes, traces } = graph;
  return {
    kind: "createGraph",
    replace: true,
    graph: {
      ...graph,
      axes: {
        ...axes,
        bottom: {
          ...axes.bottom,
          scale: logX ? "log" : "linear",
          range: bounds ? [bounds[0], bounds[1]] : "auto",
        },
        left: {
          ...axes.left,
          scale: logY ? "log" : "linear",
          range: bounds ? [bounds[2], bounds[3]] : "auto",
        },
      },
      traces: traces.map((t) => ({ ...t, visible: !hidden.includes(t.id) })),
    },
  };
}
