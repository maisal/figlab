import type { Graph } from "./graph";
import type { FunctionEntry } from "./language-messages";
import { HelpButton } from "./help";
import { FitPanel } from "./fit-panel";
import { FitRange, dataX, type Interval } from "./fit-range";
import type { FitResult } from "./fit";
import { definedView, differs } from "./view";
import type { View } from "./bridge";
import { version } from "../../package.json";
import { maxFileSize, type ProjectAction, type ProjectInfo } from "./messages";
import { useSignal } from "@preact/signals";
import { useCallback, useEffect, useRef, useLayoutEffect } from "preact/hooks";
import { Navigation, type Bounds } from "./navigation";
import { Hover } from "./hover";
import { Legend } from "./legend";
import { frames } from "./frames";
import { Painter } from "./canvas";
import { createPlotBridge, type PlotBridge } from "./bridge";
import { TableButton } from "./table";
import { ImportDialog, type Source } from "./import";
import { ColumnPanel } from "./columns";
import { categoryAxis, type Selection } from "./selection";
import type { Plot } from "./bridge";
import { statusMessage } from "./status";

function download(svg: string, id: string) {
  const url = URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = id + ".svg";
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => {
    URL.revokeObjectURL(url);
  }, 30_000);
}

export function App({
  connect = createPlotBridge,
}: {
  connect?: () => Promise<PlotBridge>;
}) {
  const input = useRef<HTMLInputElement>(null);
  const exportDialog = useRef<HTMLDialogElement>(null);
  const pendingView = useRef<View | null>(null);
  const about = useRef<HTMLDialogElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const navigation = useRef<Navigation | null>(null);
  const redraw = useRef<(() => void) | null>(null);
  const generation = useSignal(0);
  const interval = useSignal<Interval | null>(null);
  const visibleX = useSignal<Interval | null>(null);
  const fit = useRef<FitResult | null>(null);
  const paintedFit = useRef<FitResult | null>(null);
  const hoverFrame = useSignal(0);
  const unified = useSignal(false);
  const hidden = useSignal<string[]>([]);
  const logX = useSignal(false);
  const logY = useSignal(false);
  const draftCanvas = useRef<HTMLCanvasElement>(null);
  const importing = useSignal<AbortController | null>(null);
  const previewRows = useSignal(0);
  const bridge = useRef<PlotBridge | null>(null);
  const editorRevision = useSignal(0);
  const editorProject = useSignal(0);
  const commandsStarted = useSignal(false);
  const showingEditor = useSignal(false);
  const editor = useSignal<typeof import("./editor").Editor | null>(null);
  const functions = useSignal<FunctionEntry[]>([]);
  const Editor = editor.value;
  const disposed = useRef(false);
  const painter = useRef<Painter | null>(null);
  const current = useSignal<
    ({ file: string; source: Source | null } & Plot) | null
  >(null);
  const editing = useSignal<Source | null>(null);
  const rejected = useSignal<(Source & { histogram: boolean }) | null>(null);
  const busy = useSignal("");
  const error = useSignal("");
  const dragging = useSignal(false);
  const skipped = useSignal("");
  const projectDialog = useRef<HTMLDialogElement>(null);
  const project = useSignal<{
    dir: FileSystemDirectoryHandle;
    info: ProjectInfo;
  } | null>(null);
  const notice = useSignal("");
  const picker = (
    window as Window & {
      showDirectoryPicker?: (options: {
        mode: "read" | "readwrite";
      }) => Promise<FileSystemDirectoryHandle>;
    }
  ).showDirectoryPicker;

  useEffect(
    () => () => {
      disposed.current = true;
      bridge.current?.dispose();
    },
    [],
  );
  const revision = editorRevision.value;
  const availability = bridge.current?.undoStatus();
  const plot = current.value;
  const repaired = useRef<Graph | undefined>(undefined);
  const tableButton = (
    <TableButton
      file={plot?.file ?? project.value?.dir.name ?? "Data table"}
      disabled={!!busy.value}
      openSession={async () => {
        if (bridge.current) return bridge.current;
        busy.value = "Opening table…";
        try {
          const session = await connect();
          if (disposed.current) {
            session.dispose();
            throw new Error("The table has closed.");
          }
          bridge.current = session;
          return session;
        } finally {
          busy.value = "";
        }
      }}
      onClose={() => {
        if (repaired.current) commandGraph(repaired.current);
        repaired.current = undefined;
      }}
      onCommit={({ graph, columns }) => {
        commandsStarted.value = true;
        editorRevision.value++;
        const active = current.peek();
        // Restoring a chart moves Table to its toolbar. Wait for the
        // dialog to close before unmounting the current button.
        if (!active && graph?.traces.length) repaired.current = graph;
        if (active && graph) {
          generation.value++;
          fit.current = null;
          paintedFit.current = null;
          interval.value = null;
          const bars = graph.axes.bars;
          const selection =
            Array.isArray(active.selection.order) && bars && "labels" in bars
              ? { ...active.selection, order: bars.labels }
              : active.selection;
          current.value = { ...active, graph, columns, selection };
        }
      }}
    />
  );
  const bars = plot?.graph.axes.bars;
  const categorical = plot ? categoryAxis(plot.selection) : false;
  const xScale = logX.value;
  const yScale = logY.value;
  const toggle = useCallback(
    (axis: "x" | "y") => {
      if (
        !plot ||
        busy.peek() ||
        hidden.peek().length === plot.graph.traces.length
      )
        return;
      error.value = "";
      if (axis === "x") {
        if (categoryAxis(plot.selection)) {
          error.value = "E5010: log scale is not possible on a category axis";
          return;
        }
        if (plot.graph.axes.xTimeOrigin !== undefined) {
          error.value = "Choose elapsed seconds before using a log X axis.";
          return;
        }
        logX.value = !logX.peek();
      } else logY.value = !logY.peek();
    },
    [plot, busy, hidden, error, logX, logY],
  );

  const geometry = useCallback(() => {
    const box = navigation.current?.geometry();
    return box ? { ...box, logX: xScale, logY: yScale } : null;
  }, [xScale, yScale]);
  const onMode = useCallback(
    (next: boolean) => {
      unified.value = next;
    },
    [unified],
  );

  const onRange = useCallback(
    (selected: Interval) => {
      interval.value = selected;
    },
    [interval],
  );
  const onFit = useCallback(
    (result: FitResult | null) => {
      if (fit.current === result) return;
      const active = current.peek();
      const trace =
        result?.series && active
          ? active.graph.traces[active.selection.y.indexOf(result.series)]
          : undefined;
      fit.current = result && trace ? { ...result, series: trace.id } : result;
      if (result && !result.preview) editorRevision.value++;
      redraw.current?.();
    },
    [current, editorRevision],
  );

  function resetPlot() {
    generation.value++;
    fit.current = null;
    paintedFit.current = null;
    interval.value = null;
    visibleX.value = null;
    hidden.value = [];
    logX.value = false;
    logY.value = false;
  }

  useLayoutEffect(() => {
    const node = canvas.current;
    const session = bridge.current;
    if (!plot || !node || !session) return;
    const brush = (painter.current ??= new Painter());
    // One draw runs at a time. Hover must use the curve in the painted frame.
    let drawing: FitResult | null = null;
    const queue = frames(
      (frame, paint) => {
        drawing = fit.current;
        return session.draw(frame.width, paint, frame, drawing);
      },
      (data, effective, requested) => {
        nav.paint(data, effective, requested);
        paintedFit.current = drawing;
        const previous = visibleX.peek();
        const lo = dataX(effective[0], xScale);
        const hi = dataX(effective[1], xScale);
        if (lo !== previous?.[0] || hi !== previous[1])
          visibleX.value = [lo, hi];
        hoverFrame.value++;
      },
      (reason) => {
        error.value = statusMessage(reason);
        // A log axis may lose its last positive pair on a legend change.
        if (xScale || yScale) {
          logX.value = false;
          logY.value = false;
        }
      },
    );
    function request(bounds: Bounds | null) {
      if (!node?.clientWidth) return;
      const width = Math.max(
        1,
        Math.round(node.clientWidth * devicePixelRatio),
      );
      queue.request({
        width,
        bounds,
        hidden: hidden.peek(),
        logX: xScale,
        logY: yScale,
      });
    }
    const saved = definedView(plot.graph);
    const initial =
      saved.logX === xScale && saved.logY === yScale ? saved.bounds : null;
    const nav: Navigation = new Navigation(
      node,
      request,
      brush,
      initial,
      toggle,
      categorical
        ? (operation) => {
            error.value =
              "E5010: " + operation + " is not possible on a category axis";
          }
        : undefined,
    );
    navigation.current = nav;
    redraw.current = () => {
      request(nav.ranges);
    };
    return () => {
      navigation.current = null;
      redraw.current = null;
      queue.dispose();
      nav.dispose();
    };
  }, [
    plot,
    categorical,
    xScale,
    yScale,
    error,
    hidden,
    logX,
    logY,
    toggle,
    hoverFrame,
    visibleX,
  ]);

  async function toggleCommands() {
    if (busy.peek()) return;
    if (editor.peek()) {
      showingEditor.value = !showingEditor.peek();
      return;
    }
    busy.value = "Opening commands…";
    try {
      const module = await import("./editor");
      const session = bridge.current ?? (await connect());
      if (disposed.current) {
        session.dispose();
        return;
      }
      bridge.current = session;
      editor.value = module.Editor;
      showingEditor.value = true;
    } catch (reason) {
      error.value = statusMessage(reason);
    } finally {
      busy.value = "";
    }
  }

  function commandGraph(graph: Graph | undefined, columns?: Plot["columns"]) {
    const previous = current.peek();
    resetPlot();
    if (!graph?.traces.length) {
      current.value = null;
      return;
    }
    const first = graph.traces[0];
    if (!first) return;
    const view = definedView(graph);
    logX.value = view.logX;
    logY.value = view.logY;
    hidden.value = [...view.hidden];
    // Preserve Quick Plot controls only while the same columns are shown.
    const same =
      previous &&
      columns?.length !== 0 &&
      previous.graph.id === graph.id &&
      previous.graph.axes.bars?.kind === graph.axes.bars?.kind &&
      previous.graph.traces.length === graph.traces.length &&
      graph.traces.every(
        (t, i) =>
          t.x === previous.graph.traces[i]?.x &&
          t.y === previous.graph.traces[i].y,
      );
    const bars = graph.axes.bars;
    current.value = same
      ? {
          ...previous,
          graph,
          columns: columns ?? previous.columns,
          selection:
            bars && "labels" in bars && Array.isArray(previous.selection.order)
              ? { ...previous.selection, order: bars.labels }
              : previous.selection,
        }
      : {
          graph,
          file: graph.id,
          source: null,
          columns: [],
          summary: "Commands",
          selection: {
            x: first.x,
            y: graph.traces.map((t) => t.y),
            bars: graph.axes.bars?.kind,
          },
          readOnly: true,
        };
  }

  async function changeHistory(direction: "undo" | "redo") {
    const session = bridge.current;
    if (!session || busy.peek() || !session.undoStatus()[direction]) return;
    busy.value = direction === "undo" ? "Undoing…" : "Redoing…";
    error.value = "";
    try {
      const state = await session.travel(direction);
      const { graph, info, sources } = state;
      if (graph && info && graph.traces.length) {
        resetPlot();
        const view = definedView(graph);
        logX.value = view.logX;
        logY.value = view.logY;
        hidden.value = [...view.hidden];
        const source = state.file;
        current.value = {
          ...info,
          graph,
          file: source?.name ?? project.peek()?.dir.name ?? graph.id,
          source: source ? { file: source, overrides: state.overrides } : null,
        };
      } else commandGraph(graph, []);
      const opened = project.peek();
      if (opened && sources)
        project.value = { ...opened, info: { ...opened.info, sources } };
      notice.value =
        direction === "undo" ? "Undid the last change." : "Redid the change.";
      editorRevision.value++;
    } catch (reason) {
      error.value = statusMessage(reason);
    } finally {
      busy.value = "";
    }
  }

  async function openFile(
    file: File | undefined,
    overrides?: Source["overrides"],
    histogram = false,
  ) {
    if (!file) return;
    if (busy.value) {
      skipped.value = "Please drop " + file.name + " again when ready.";
      return;
    }
    rejected.value = null;
    skipped.value = "";
    busy.value = "Reading " + file.name;
    error.value = "";
    const controller = file.size > 1024 * 1024 ? new AbortController() : null;
    importing.value = controller;
    previewRows.value = 0;
    try {
      const session = bridge.current ?? (await connect());
      if (disposed.current) {
        session.dispose();
        return;
      }
      bridge.current = session;
      const next = await session.open(
        file,
        controller
          ? {
              signal: controller.signal,
              preview: (view, rows) => {
                const node = draftCanvas.current;
                if (!node || disposed.current) return;
                (painter.current ??= new Painter()).paint(node, view);
                previewRows.value = rows;
              },
            }
          : undefined,
        overrides,
        histogram,
      );
      const correction = overrides && current.value?.source?.file === file;
      resetPlot();
      if (!correction) {
        project.value = null;
        functions.value = [];
        commandsStarted.value = false;
        editorProject.value++;
      }
      editorRevision.value++;
      notice.value = "";
      current.value = { file: file.name, source: { file, overrides }, ...next };
    } catch (reason) {
      if (!controller?.signal.aborted) {
        error.value = statusMessage(reason);
        if (bridge.current && file.size <= maxFileSize)
          rejected.value = {
            file,
            overrides,
            histogram: error.value.endsWith("not in ascending order"),
          };
      }
    } finally {
      importing.value = null;
      previewRows.value = 0;
      busy.value = "";
    }
  }

  async function select(selection: Selection) {
    const session = bridge.current;
    if (!plot || !session || busy.value) return;
    busy.value = "Updating columns…";
    error.value = "";
    try {
      const next = await session.select(selection);
      resetPlot();
      current.value = { file: plot.file, source: plot.source, ...next };
      editorRevision.value++;
    } catch (reason) {
      error.value = statusMessage(reason);
    } finally {
      busy.value = "";
    }
  }

  function currentView(): View {
    return {
      bounds: navigation.current?.ranges ?? null,
      hidden: hidden.peek(),
      logX: logX.peek(),
      logY: logY.peek(),
    };
  }

  async function folder(action: ProjectAction["action"] | "copy", name = "") {
    if (!picker || busy.peek()) return;
    projectDialog.current?.close();
    busy.value =
      action === "open"
        ? "Opening project…"
        : action === "bind"
          ? "Checking source…"
          : "Saving project…";
    error.value = "";
    try {
      const existing = action === "save" && project.peek()?.dir;
      const dir =
        existing ||
        (await picker.call(window, {
          mode: action === "save" || action === "copy" ? "readwrite" : "read",
        }));
      if (existing) {
        const handle = dir as FileSystemDirectoryHandle & {
          requestPermission?: (options: {
            mode: "readwrite";
          }) => Promise<PermissionState>;
        };
        if (
          handle.requestPermission &&
          (await handle.requestPermission({ mode: "readwrite" })) !== "granted"
        )
          throw new Error("Write permission denied. Save to a new folder.");
      }
      const session = bridge.current ?? (await connect());
      if (disposed.current) {
        session.dispose();
        return;
      }
      bridge.current = session;
      const info = await session.project(
        action === "bind"
          ? { action, dir, name }
          : { action: action === "copy" ? "save" : action, dir },
      );
      if (action === "bind") {
        editorRevision.value++;
        notice.value = "Source connected for this session: " + name;
        return;
      }
      project.value = { dir, info };
      if (action === "open") {
        functions.value = info.functions;
        editorProject.value++;
        editorRevision.value++;
        commandsStarted.value = false;
        resetPlot();
        rejected.value = null;
        skipped.value = "";
        current.value = info.plot
          ? { ...info.plot, file: dir.name, source: null }
          : null;
        if (info.plot) {
          const view = definedView(info.plot.graph);
          logX.value = view.logX;
          logY.value = view.logY;
          hidden.value = [...view.hidden];
        }
      }
      notice.value =
        (action === "open" ? "Opened " : "Saved ") +
        dir.name +
        " · revision " +
        String(info.revision) +
        (info.recovery ? " · Recovered project. Save to a new folder." : "");
    } catch (reason) {
      if (!(reason instanceof DOMException && reason.name === "AbortError"))
        error.value = statusMessage(reason);
    } finally {
      busy.value = "";
    }
  }

  useEffect(() => {
    function saveProject(event: KeyboardEvent) {
      if (
        event.defaultPrevented ||
        !picker ||
        !(event.metaKey || event.ctrlKey) ||
        event.key.toLowerCase() !== "s" ||
        (!current.peek() && !project.peek() && !commandsStarted.peek()) ||
        document.querySelector("dialog[open]")
      )
        return;
      event.preventDefault();
      void folder(event.shiftKey ? "copy" : "save");
    }
    function historyKey(event: KeyboardEvent) {
      if (
        event.defaultPrevented ||
        document.querySelector("dialog[open]") ||
        !(event.ctrlKey || event.metaKey) ||
        event.altKey ||
        !(event.target instanceof HTMLElement) ||
        event.target.isContentEditable ||
        event.target.closest("input,select,textarea,dialog,.cm-editor")
      )
        return;
      const key = event.key.toLowerCase();
      if (key !== "z" && key !== "y") return;
      event.preventDefault();
      void changeHistory(key === "y" || event.shiftKey ? "redo" : "undo");
    }
    window.addEventListener("keydown", historyKey);
    window.addEventListener("keydown", saveProject);
    return () => {
      window.removeEventListener("keydown", historyKey);
      window.removeEventListener("keydown", saveProject);
    };
  });

  function chooseExport() {
    if (!plot || busy.value) return;
    const view = currentView();
    if (differs(plot.graph, view)) {
      pendingView.current = view;
      exportDialog.current?.showModal();
    } else void save();
  }

  async function save(view?: View, exportSvg = true) {
    const session = bridge.current;
    if (!plot || !session || busy.value) return;
    busy.value = exportSvg ? "Preparing SVG…" : "Applying view…";
    error.value = "";
    try {
      if (view && differs(plot.graph, view)) {
        const graph = await session.applyView(view);
        current.value = { ...plot, graph };
        editorRevision.value++;
      }
      if (exportSvg)
        await session.svg(fit.current, (svg) => {
          download(svg, plot.graph.id);
        });
      if (exportSvg) editorRevision.value++;
    } catch (reason) {
      error.value = statusMessage(reason);
    } finally {
      busy.value = "";
    }
  }

  return (
    <div
      class={dragging.value ? "workspace dragging" : "workspace"}
      onDragOver={(event) => {
        event.preventDefault();
        if (!event.currentTarget.querySelector("dialog[open]"))
          dragging.value = true;
      }}
      onDragLeave={(event) => {
        if (!(
          event.relatedTarget instanceof Node &&
          event.currentTarget.contains(event.relatedTarget)
        ))
          dragging.value = false;
      }}
      onDrop={(event) => {
        event.preventDefault();
        dragging.value = false;
        if (event.currentTarget.querySelector("dialog[open]")) return;
        void openFile(event.dataTransfer?.files[0]);
      }}
    >
      <header>
        <div class="brand">
          <svg viewBox="0 0 34 34" aria-hidden="true">
            <rect width="34" height="34" rx="9" fill="currentColor" />
            <path
              d="M6 24h5l5-15 5 12 3-6h4"
              stroke="white"
              fill="none"
              stroke-width="2.4"
              stroke-linejoin="round"
              stroke-linecap="round"
            />
          </svg>
          figlab
        </div>
        <span class="section">Quick Plot</span>
        {availability &&
          (plot ||
            commandsStarted.value ||
            availability.undo ||
            availability.redo) && (
            <div
              role="group"
              aria-label="Project changes"
              class="change-buttons"
            >
              <button
                title="Undo project change (Ctrl or ⌘ Z)"
                disabled={!!busy.value || !availability.undo}
                onClick={() => void changeHistory("undo")}
              >
                Undo
              </button>
              <button
                title="Redo project change (Ctrl or ⌘ Shift Z)"
                disabled={!!busy.value || !availability.redo}
                onClick={() => void changeHistory("redo")}
              >
                Redo
              </button>
            </div>
          )}
        <input
          ref={input}
          type="file"
          hidden
          aria-label="Data file"
          onChange={(event) => {
            void openFile(event.currentTarget.files?.[0]);
            event.currentTarget.value = "";
          }}
        />
        {plot && (
          <button
            class="secondary"
            disabled={!!busy.value}
            onClick={() => input.current?.click()}
          >
            Open file
          </button>
        )}
        {!plot && tableButton}
        <a
          class="reference"
          href="./reference.html"
          target="_blank"
          rel="noopener"
        >
          Reference
        </a>
        {picker && (
          <button
            class="help"
            disabled={!!busy.value}
            aria-haspopup="dialog"
            onClick={() => projectDialog.current?.showModal()}
          >
            Project
          </button>
        )}
        <button
          class="commands-toggle"
          aria-expanded={showingEditor.value}
          disabled={!!busy.value}
          onClick={() => void toggleCommands()}
        >
          Commands
        </button>
        <HelpButton functions={functions.value} />
        <button
          class="about"
          aria-haspopup="dialog"
          onClick={() => about.current?.showModal()}
        >
          About
        </button>
      </header>
      <dialog
        ref={projectDialog}
        aria-labelledby="project-title"
        class="project"
      >
        <h2 id="project-title">Project folder</h2>
        <p>
          {project.value
            ? project.value.dir.name +
              " · Graphs " +
              String(project.value.info.graphs) +
              " · Functions " +
              String(functions.value.length)
            : "Choose an empty folder for the first save."}
        </p>
        <p>
          Opening a project replaces the current plot. Source access lasts for
          this session.
        </p>
        <button class="secondary" onClick={() => void folder("open")}>
          Open project
        </button>
        <button
          disabled={!plot && !project.value && !commandsStarted.value}
          onClick={() => void folder("save")}
        >
          Save project
        </button>
        {project.value && (
          <button class="secondary" onClick={() => void folder("copy")}>
            Save as
          </button>
        )}
        {project.value?.info.sources.map((name) => (
          <button
            key={name}
            class="secondary"
            onClick={() => void folder("bind", name)}
          >
            Connect source {name}
          </button>
        ))}
        <form method="dialog">
          <button class="secondary">Close</button>
        </form>
      </dialog>
      <dialog ref={about} aria-labelledby="about-title">
        <h2 id="about-title">About figlab</h2>
        <p>Version {version}</p>
        <p>
          Quick Plot draws lines, bar charts and histograms in your browser.
        </p>
        <a href="./THIRD-PARTY-NOTICES.html" target="_blank" rel="noopener">
          Third-party notices
        </a>
        <form method="dialog">
          <button>Close</button>
        </form>
      </dialog>
      <dialog
        ref={exportDialog}
        aria-labelledby="export-title"
        class="export-choice"
      >
        <h2 id="export-title">Save SVG</h2>
        <p>
          The current view differs from the saved figure. Which version should
          the SVG use?
        </p>
        <form method="dialog">
          <button
            class="secondary"
            onClick={() => {
              void save();
            }}
          >
            Export as defined
          </button>
          <p>Keep the figure’s axis settings and series visibility.</p>
          <button
            onClick={() => {
              if (pendingView.current) void save(pendingView.current);
            }}
          >
            Export as shown
          </button>
          <p>
            Apply the current ranges, scales and visible series to the figure
            before exporting.
          </p>
          <button class="secondary">Cancel</button>
        </form>
      </dialog>
      {editing.value && bridge.current && (
        <ImportDialog
          source={editing.value}
          session={bridge.current}
          onClose={() => {
            editing.value = null;
          }}
          onImport={({ file, overrides }) => {
            editing.value = null;
            void openFile(file, overrides);
          }}
        />
      )}
      {Editor && bridge.current && (
        <Editor
          session={bridge.current}
          visible={showingEditor.value}
          disabled={!!busy.value}
          revision={revision}
          projectId={editorProject.value}
          begin={(label) => {
            if (busy.peek()) return false;
            busy.value = label;
            error.value = "";
            return true;
          }}
          finish={(changed) => {
            if (changed) {
              commandsStarted.value = true;
              editorRevision.value++;
            }
            busy.value = "";
          }}
          graph={commandGraph}
          functions={(entries) => {
            functions.value = entries;
          }}
        />
      )}
      {availability?.limited && (
        <p class="undo-limit" role="status">
          Earlier changes are outside the 100 MB data undo limit.
        </p>
      )}
      <div class="stage">
        {importing.value && (
          <section class="importing" aria-label="Import in progress">
            <div class="toolbar">
              <strong>
                {previewRows.value
                  ? "Preview · first " +
                    previewRows.value.toLocaleString("en-US") +
                    " rows"
                  : "Reading data…"}
              </strong>
              <button
                class="secondary"
                onClick={() => importing.value?.abort()}
              >
                Cancel
              </button>
            </div>
            <div class={previewRows.value ? "page" : "page waiting"}>
              <canvas ref={draftCanvas} aria-label="Partial plot" role="img" />
            </div>
          </section>
        )}
        {plot ? (
          <div class="result" hidden={!!importing.value}>
            <div class="toolbar">
              <div class="file">
                <h1 title={plot.file}>{plot.file}</h1>
                <span>
                  {plot.graph.axes.left.label} vs {plot.graph.axes.bottom.label}
                </span>
              </div>
              {tableButton}
              <button
                disabled={!!busy.value}
                onClick={chooseExport}
                aria-haspopup="dialog"
              >
                Save SVG
              </button>
            </div>
            <div class="plot-grid">
              <div class="chart">
                <div class="page">
                  <canvas
                    ref={canvas}
                    tabIndex={-1}
                    role="img"
                    aria-label={
                      plot.graph.axes.left.label +
                      " vs " +
                      plot.graph.axes.bottom.label
                    }
                  />
                  {hoverFrame.value > 0 &&
                    canvas.current &&
                    !bars &&
                    !importing.value && (
                      <FitRange
                        canvas={canvas.current}
                        frame={hoverFrame.value}
                        geometry={geometry}
                        range={interval.value}
                        onRange={onRange}
                      />
                    )}
                  {hoverFrame.value > 0 &&
                    canvas.current &&
                    bridge.current &&
                    !importing.value && (
                      <Hover
                        key={hoverFrame.value}
                        canvas={canvas.current}
                        plot={plot}
                        fit={paintedFit.current}
                        hidden={hidden.value}
                        unified={unified.value}
                        onMode={onMode}
                        geometry={geometry}
                        query={bridge.current.hover}
                      />
                    )}
                </div>
                <Legend
                  traces={plot.graph.traces}
                  hidden={hidden.value}
                  onChange={(ids) => {
                    hidden.value = ids;
                    redraw.current?.();
                  }}
                />
                <div class="view-tools">
                  <button
                    class="secondary"
                    type="button"
                    onClick={() => navigation.current?.reset()}
                  >
                    Reset view
                  </button>
                  {plot.graph.axes.bottom.range !== "auto" && (
                    <button
                      class="secondary"
                      type="button"
                      onClick={() => navigation.current?.reset(true)}
                    >
                      Auto range
                    </button>
                  )}
                  {(["x", "y"] as const).map((axis) => (
                    <button
                      type="button"
                      class="secondary"
                      aria-pressed={axis === "x" ? xScale : yScale}
                      disabled={
                        !!busy.value ||
                        hidden.value.length === plot.graph.traces.length ||
                        (axis === "x" &&
                          (categorical ||
                            plot.graph.axes.xTimeOrigin !== undefined))
                      }
                      onClick={() => {
                        toggle(axis);
                      }}
                    >
                      Log {axis.toUpperCase()}
                    </button>
                  ))}
                  <button
                    type="button"
                    class="secondary"
                    aria-pressed={unified.value}
                    title="Show all visible series at the nearest X (H)"
                    onClick={() => {
                      onMode(!unified.value);
                    }}
                  >
                    Unified hover
                  </button>
                  <button
                    class="secondary"
                    type="button"
                    disabled={
                      !!busy.value || !differs(plot.graph, currentView())
                    }
                    onClick={() => {
                      void save(currentView(), false);
                    }}
                  >
                    Apply view to figure
                  </button>
                  <span>
                    {categorical
                      ? "Categories have a fixed X axis · Log Y needs positive data"
                      : "Drag or scroll to zoom · Space + drag to pan · L over an axis for log"}
                  </span>
                </div>
                <div class="caption">
                  <span>
                    {plot.graph.size.plotWidth} × {plot.graph.size.plotHeight}{" "}
                    plot area
                  </span>
                  <span>
                    {hidden.value.length === plot.graph.traces.length
                      ? "All series hidden"
                      : xScale || yScale
                        ? "Log " +
                          (xScale && yScale ? "X and Y" : xScale ? "X" : "Y")
                        : plot.graph.axes.xTimeOrigin !== undefined
                          ? "Date and time"
                          : categorical
                            ? "Category axis"
                            : bars?.kind === "histogram"
                              ? "Histogram"
                              : plot.selection.elapsed
                                ? "Elapsed seconds"
                                : "Linear axes"}
                  </span>
                </div>
              </div>
              <div class="quick-panel">
                {plot.readOnly ? (
                  <p>
                    Use Commands to edit this graph. You can also inspect the
                    plot and save an SVG.
                  </p>
                ) : (
                  <ColumnPanel
                    columns={plot.columns}
                    summary={plot.summary}
                    onEdit={
                      plot.source
                        ? () => {
                            editing.value = plot.source;
                          }
                        : undefined
                    }
                    labels={
                      bars && bars.kind !== "histogram"
                        ? bars.labels
                        : undefined
                    }
                    selection={plot.selection}
                    colors={
                      new Map(
                        plot.graph.traces.map((trace, index) => [
                          plot.selection.y[index] ?? trace.id,
                          trace.style.color,
                        ]),
                      )
                    }
                    disabled={!!busy.value}
                    onSelect={(next) => {
                      void select(next);
                    }}
                  />
                )}
                {!plot.readOnly && !bars && bridge.current && (
                  <FitPanel
                    key={generation.value}
                    columns={plot.columns}
                    x={plot.selection.x}
                    series={plot.selection.y.filter(
                      (_, index) =>
                        !hidden.value.includes(
                          plot.graph.traces[index]?.id ?? "",
                        ),
                    )}
                    range={interval.value ?? visibleX.value}
                    selected={!!interval.value}
                    onClear={() => {
                      interval.value = null;
                    }}
                    request={bridge.current.fit}
                    savedFit={plot.graph.traces.some((t) => !!t.overlay)}
                    onOff={() => {
                      void bridge.current
                        ?.clearFit()
                        .then((graph) => {
                          if (graph && current.peek() === plot) {
                            current.value = { ...plot, graph };
                            editorRevision.value++;
                          }
                          redraw.current?.();
                        })
                        .catch((reason: unknown) => {
                          error.value = statusMessage(reason);
                        });
                    }}
                    onResult={onFit}
                    disabled={!!busy.value}
                  />
                )}
              </div>
            </div>
          </div>
        ) : (
          <section class="drop" hidden={!!importing.value}>
            <svg
              class="example"
              viewBox="0 0 164 78"
              fill="none"
              aria-hidden="true"
            >
              <path
                d="M8 12h148M8 36h148M8 60h148"
                stroke="#d8e5e0"
                stroke-dasharray="3 4"
              />
              <path
                d="M8 65l12-3 11-7 7 3 12-10 9-1 9-9 9 5 9-17 8 5 10-20 8 12 9-7 9 14 11-3 15 9"
                stroke="currentColor"
                stroke-width="3"
                stroke-linejoin="round"
                stroke-linecap="round"
              />
              <circle
                cx="104"
                cy="11"
                r="5"
                fill="currentColor"
                stroke="white"
                stroke-width="2"
              />
            </svg>
            <h1>Drop a data file to plot it</h1>
            <p>
              Open a CSV, TSV or text table with at least two columns.
              <br />
              Use an ascending X for lines or a text column for categories.
            </p>
            <button
              disabled={!!busy.value}
              onClick={() => input.current?.click()}
            >
              Choose file
            </button>
          </section>
        )}
        <div class="notice" role="status">
          {busy.value ||
            (error.value ? (
              <span class="error">{error.value}</span>
            ) : (
              notice.value || "Files stay on this device."
            ))}
          {rejected.value && !busy.value && (
            <div>
              <button
                class="edit-settings"
                onClick={() => {
                  editing.value = rejected.value;
                }}
              >
                Edit settings for {rejected.value.file.name}
              </button>
              {rejected.value.histogram && (
                <button
                  class="edit-settings"
                  onClick={() => {
                    const attempt = rejected.peek();
                    if (attempt)
                      void openFile(attempt.file, attempt.overrides, true);
                  }}
                >
                  Plot histogram
                </button>
              )}
            </div>
          )}
          {skipped.value && <div>{skipped.value}</div>}
        </div>
      </div>
    </div>
  );
}
