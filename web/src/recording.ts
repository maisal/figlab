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
  previous?: Entry;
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
  private last?: Entry;
  private sealed = 0;

  // The immutable prefix can be shared by every graph edit. An undo step
  // must not copy the entire recording or reformat earlier statements.
  fork() {
    return Object.assign(new Recording(), this);
  }

  private append(entry: Entry, replace = false) {
    this.last = {
      ...entry,
      previous: replace ? this.last?.previous : this.last,
    };
  }

  get revision() {
    return this.sequence;
  }

  coalesces(key: string) {
    return this.sequence > this.sealed && this.last?.fit?.key === key;
  }

  private names = new Set<string>();
  private results = new Map<string, string>();
  private applied = 0;

  reserve(paths: string[]) {
    let changed = false;
    for (const path of paths) {
      const first = path.split(".")[1];
      if (first && !this.names.has(first.toLowerCase())) {
        if (!changed) this.names = new Set(this.names);
        changed = true;
        this.names.add(first.toLowerCase());
      }
    }
  }

  free(prefix: string) {
    let i = 1;
    while (this.names.has(prefix + String(i))) i++;
    return "root." + prefix + String(i);
  }

  add(text: string) {
    this.append({
      sequence: ++this.sequence,
      text: text.trimEnd() + "\n",
    });
  }

  // Replace just the live tail. An intervening command, save or export
  // makes the previous fit observable and starts another group.
  planFit(graph: Graph, trace: Trace, request: FitRequest, result: FitResult) {
    const key = graph.id + "." + trace.id;
    const previous = this.last;
    const tail = this.coalesces(key) ? previous?.fit : undefined;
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
        this.reserve([path]);
        this.results = new Map(this.results).set(key, path);
        this.append(
          {
            sequence: ++this.sequence,
            text: [
              ...clear,
              command,
              summary,
              binding(graph, trace, path),
              "",
            ].join("\n"),
            fit: { key, path, replace, installed, command: live, clear },
          },
          !!tail,
        );
      },
    };
  }

  // A graph-only step shares its data with the current state, even
  // when a later save or inspection has since installed the fit folder.
  shareData(current: Recording) {
    this.applied = current.applied;
  }

  pending() {
    const pending: Entry[] = [];
    for (let e = this.last; e && e.sequence > this.applied; e = e.previous)
      if (e.fit) pending.push(e);
    return pending.reverse();
  }

  materialized(sequence: number) {
    this.applied = sequence;
  }

  text() {
    if (this.error) throw this.error;
    const parts: string[] = [];
    for (let e = this.last; e; e = e.previous) parts.push(e.text);
    return parts.reverse().join("");
  }

  saved() {
    // A save ends a fit group. Keep the suffix so undo can replace the
    // saved history with the selected branch on the next explicit save.
    this.sealed = this.sequence;
  }
}
