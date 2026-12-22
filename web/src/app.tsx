import { useSignal } from "@preact/signals";
import { useEffect, useRef } from "preact/hooks";
import { Painter } from "./canvas";
import { createPlotBridge, type PlotBridge } from "./bridge";
import type { Graph } from "./graph";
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
  const about = useRef<HTMLDialogElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const bridge = useRef<PlotBridge | null>(null);
  const disposed = useRef(false);
  const painter = useRef<Painter | null>(null);
  const current = useSignal<{ file: string; graph: Graph } | null>(null);
  const busy = useSignal("");
  const error = useSignal("");
  const dragging = useSignal(false);
  const skipped = useSignal("");

  useEffect(
    () => () => {
      disposed.current = true;
      bridge.current?.dispose();
    },
    [],
  );
  const plot = current.value;
  useEffect(() => {
    const node = canvas.current;
    const session = bridge.current;
    if (!plot || !node || !session) return;
    const brush = (painter.current ??= new Painter());
    let frame = 0;
    let active = true;
    const resize = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const width = Math.max(
          1,
          Math.round(node.clientWidth * devicePixelRatio),
        );
        void session
          .draw(width, (view) => {
            if (active) brush.paint(node, view);
          })
          .catch((reason: unknown) => {
            if (active) error.value = statusMessage(reason);
          });
      });
    };
    const observer = new ResizeObserver(resize);
    observer.observe(node);
    return () => {
      active = false;
      cancelAnimationFrame(frame);
      observer.disconnect();
    };
  }, [plot, error]);

  async function openFile(file: File | undefined) {
    if (!file) return;
    if (busy.value) {
      skipped.value = "Please drop " + file.name + " again when ready.";
      return;
    }
    skipped.value = "";
    busy.value = "Reading " + file.name;
    error.value = "";
    try {
      const session = bridge.current ?? (await connect());
      if (disposed.current) {
        session.dispose();
        return;
      }
      bridge.current = session;
      const graph = await session.open(file);
      current.value = { file: file.name, graph };
    } catch (reason) {
      error.value = statusMessage(reason);
    } finally {
      busy.value = "";
    }
  }

  async function save() {
    const session = bridge.current;
    if (!plot || !session || busy.value) return;
    busy.value = "Preparing SVG…";
    error.value = "";
    try {
      download(await session.svg(), plot.graph.id);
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
        <input
          ref={input}
          type="file"
          hidden
          accept=".csv,text/csv"
          aria-label="CSV file"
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
            Open CSV
          </button>
        )}
        <button
          class="about"
          aria-haspopup="dialog"
          onClick={() => about.current?.showModal()}
        >
          About
        </button>
      </header>
      <dialog ref={about} aria-labelledby="about-title">
        <h2 id="about-title">About figlab</h2>
        <p>Quick Plot turns a CSV file into a line graph in your browser.</p>
        <a href="./THIRD-PARTY-NOTICES.html" target="_blank" rel="noopener">
          Third-party notices
        </a>
        <form method="dialog">
          <button>Close</button>
        </form>
      </dialog>
      <div class="stage">
        {plot ? (
          <div class="result">
            <div class="toolbar">
              <div class="file">
                <h1 title={plot.file}>{plot.file}</h1>
                <span>
                  {plot.graph.axes.left.label} vs {plot.graph.axes.bottom.label}
                </span>
              </div>
              <button
                disabled={!!busy.value}
                onClick={() => {
                  void save();
                }}
              >
                Save SVG
              </button>
            </div>
            <div class="page">
              <canvas
                ref={canvas}
                role="img"
                aria-label={
                  plot.graph.axes.left.label +
                  " vs " +
                  plot.graph.axes.bottom.label
                }
              />
            </div>
            <div class="caption">
              <span>
                {plot.graph.size.plotWidth} × {plot.graph.size.plotHeight} plot
                area
              </span>
              <span>Linear axes</span>
            </div>
          </div>
        ) : (
          <section class="drop">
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
            <h1>Drop a CSV to plot it</h1>
            <p>
              Use a header row and numeric columns in a UTF-8 file.
              <br />
              Sort by the first column (x). The second column is y.
            </p>
            <button
              disabled={!!busy.value}
              onClick={() => input.current?.click()}
            >
              Choose CSV
            </button>
          </section>
        )}
        <div class="notice" role="status">
          {busy.value ||
            (error.value ? (
              <span class="error">{error.value}</span>
            ) : (
              "Files stay on this device."
            ))}
          {skipped.value && <div>{skipped.value}</div>}
        </div>
      </div>
    </div>
  );
}
