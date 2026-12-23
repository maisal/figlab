import type { Graph, Trace } from "./graph";
import type { FitRequest, FitResult } from "./fit";
import type { Selection } from "./selection";

export function graphCommands(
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
  return lines.join("\n") + "\n";
}

export function viewCommand(graph: Graph) {
  const { id, axes } = graph;
  const limits = (range: "auto" | [number, number]) =>
    range === "auto" ? range : range.join("..");
  const hidden = graph.traces
    .filter((t) => t.visible === false)
    .map((t) => t.id);
  return (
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
    JSON.stringify(hidden)
  );
}

export function binding(graph: Graph, trace: Trace, path = "") {
  return "style " + graph.id + " " + trace.id + ' overlay="' + path + '"';
}

type Entry = {
  sequence: number;
  text: string;
  fit?: {
    key: string;
    path: string;
    replace: boolean;
    installed: boolean;
    command: string;
    clear: string[];
  };
};

function number(value: number) {
  if (!Number.isFinite(value))
    throw new Error("Cannot record a nonfinite fit setting");
  return Object.is(value, -0) ? "-0" : String(value);
}

// The graph owner assigns a sequence only when a change is accepted. The
// worker formats the ordered suffix and owns all arrays and saved history.
export class Recording {
  private error?: Error;
  block(reason: unknown) {
    this.error =
      reason instanceof Error ? reason : new Error("Cannot record the file");
  }
  private sequence = 0;
  private entries: Entry[] = [];
  private names = new Set<string>();
  private results = new Map<string, string>();
  private applied = 0;

  reserve(paths: string[]) {
    for (const path of paths) {
      const first = path.split(".")[1];
      if (first) this.names.add(first.toLowerCase());
    }
  }

  free(prefix: string) {
    let i = 1;
    while (this.names.has(prefix + String(i))) i++;
    return "root." + prefix + String(i);
  }

  add(text: string) {
    this.entries.push({
      sequence: ++this.sequence,
      text: text.trimEnd() + "\n",
    });
  }

  // Replace just the live tail. An intervening command, save or export
  // makes the previous fit observable and starts another group.
  planFit(graph: Graph, trace: Trace, request: FitRequest, result: FitResult) {
    const key = graph.id + "." + trace.id;
    const previous = this.entries.at(-1);
    const tail = previous?.fit?.key === key ? previous.fit : undefined;
    const known = this.results.get(key);
    const path = known ?? this.free("fit");
    const replace = tail?.replace ?? !!known;
    const folder = trace.y.slice(0, trace.y.lastIndexOf("."));
    const words = ["fit", trace.y, "vs", trace.x, "model=" + request.model];
    if (request.initial)
      words.push(
        "init=(" +
          result.parameters
            .map((p, i) => p.name + "=" + number(request.initial?.[i] ?? NaN))
            .join(", ") +
          ")",
      );
    words.push("range=" + request.range.map(number).join(".."));
    if (request.sigma) words.push("sigma=" + folder + "." + request.sigma);
    words.push("into=" + path);
    if (replace) words.push("replace=true");
    const command = words.join(" ");
    const summary =
      "// " +
      path +
      " " +
      request.model +
      " npts=" +
      String(result.npts) +
      (result.converged ? "" : " (not converged)") +
      " " +
      "chisq=" +
      String(result.chisq ?? "NaN") +
      " " +
      result.parameters
        .map(
          (p) =>
            p.name + "=" + String(p.value) + " ± " + String(p.error ?? "NaN"),
        )
        .join(" ");
    // A rejected command may already have read the previous result. Only
    // the live store needs replacement. Replay sees the final fit alone.
    const installed =
      !!tail &&
      (tail.installed || (previous?.sequence ?? Infinity) <= this.applied);
    const live = installed && !replace ? command + " replace=true" : command;
    const clear =
      tail?.clear ??
      graph.traces
        .filter((t) => t.id !== trace.id && t.overlay)
        .map((t) => binding(graph, t));
    return {
      path,
      commit: () => {
        if (tail) this.entries.pop();
        this.reserve([path]);
        this.results.set(key, path);
        this.entries.push({
          sequence: ++this.sequence,
          text: [
            ...clear,
            command,
            summary,
            binding(graph, trace, path),
            "",
          ].join("\n"),
          fit: { key, path, replace, installed, command: live, clear },
        });
      },
    };
  }

  pending() {
    return this.entries.filter((e) => e.sequence > this.applied && e.fit);
  }

  materialized(sequence: number) {
    this.applied = sequence;
  }

  text() {
    if (this.error) throw this.error;
    return this.entries.map((e) => e.text).join("");
  }

  saved() {
    this.entries = [];
  }
}
