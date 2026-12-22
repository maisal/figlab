import { useSignal } from "@preact/signals";
import { useLayoutEffect, useMemo, useRef } from "preact/hooks";
import type { Plot } from "./bridge";
import type { FitResult } from "./fit";
import type { Trace } from "./graph";
import type { Bounds } from "./navigation";
import "./hover.css";

export type HoverQuery = {
  bounds: Bounds;
  width: number;
  height: number;
  x: number;
  y: number;
  logX: boolean;
  logY: boolean;
  unified: boolean;
};

export type Hit = {
  series: number;
  index: number;
  x: number;
  y: number;
  px: number;
  py: number;
};

type Geometry = Omit<HoverQuery, "x" | "y" | "unified"> & {
  left: number;
  top: number;
};
type Props = {
  canvas: HTMLCanvasElement;
  plot: Plot;
  fit?: FitResult | null;
  hidden: readonly string[];
  unified: boolean;
  onMode: (unified: boolean) => void;
  geometry: () => Geometry | null;
  query: (
    paths: [Trace["x"], Trace["y"]][],
    options: HoverQuery,
  ) => Promise<Hit[]>;
};

type Request = { options: HoverQuery; pin: boolean };
type ModelHit = Omit<Hit, "index"> & { model: string };
type Reading = {
  options: HoverQuery;
  left: number;
  top: number;
  hits: (Hit | ModelHit)[];
};

// Match the fit stroke in figlab-render/src/fit.rs.
const fitColor = "#be3050";

function fraction(value: number, lo: number, hi: number) {
  const span = hi - lo;
  return Number.isFinite(span)
    ? (value - lo) / span
    : (value / 2 - lo / 2) / (hi / 2 - lo / 2);
}

// Read the model values sampled by Rust. Interpolating between samples
// would report a value that the model never evaluated.
function withFit(hits: Hit[], q: HoverQuery, fit: FitResult, series: number) {
  const [x0, x1, y0, y1] = q.bounds;
  const { curve, model } = fit;
  function valid(i: number) {
    const x = curve[i],
      y = curve[i + 1];
    return (
      x != null &&
      y != null &&
      Number.isFinite(x) &&
      Number.isFinite(y) &&
      (!q.logX || x > 0) &&
      (!q.logY || y > 0)
    );
  }
  const original = hits[0];
  let distance =
    original && !q.unified
      ? Math.hypot(original.px - q.x, original.py - q.y)
      : Infinity;
  let nearest: ModelHit | undefined;
  for (let i = 0; i < curve.length; i += 2) {
    const x = curve[i],
      y = curve[i + 1];
    // The renderer skips isolated samples between gaps.
    if (x == null || y == null || !valid(i) || !(valid(i - 2) || valid(i + 2)))
      continue;
    const u = q.logX ? Math.log10(x) : x;
    const v = q.logY ? Math.log10(y) : y;
    if (u < x0 || u > x1 || v < y0 || v > y1) continue;
    const px = fraction(u, x0, x1) * q.width;
    const py = (1 - fraction(v, y0, y1)) * q.height;
    const d = q.unified ? Math.abs(px - q.x) : Math.hypot(px - q.x, py - q.y);
    // Allow for roundoff between the worker and browser projections.
    if ((d <= 8 || (q.unified && original)) && d + 1e-9 < distance) {
      distance = d;
      nearest = { series, model, x, y, px, py };
    }
  }
  if (!nearest) return hits;
  return q.unified ? [...hits, nearest] : [nearest];
}

function raw(value: number) {
  return Object.is(value, -0) ? "-0" : String(value);
}

function number(value: number) {
  if (Object.is(value, -0)) return "-0";
  const rounded = value.toPrecision(6);
  return Number.isFinite(Number(rounded)) ? String(Number(rounded)) : rounded;
}

function date(seconds: number) {
  if (seconds < -62_135_596_800 || seconds >= 253_402_300_800) return "—";
  const time = new Date(Math.floor(seconds) * 1000);
  return Number.isFinite(time.valueOf())
    ? time.toISOString().slice(0, 19)
    : "—";
}

// Fit x values are elapsed seconds and can fall between timestamp rows.
function timestamp(hit: Hit | ModelHit, origin?: number) {
  if (!("model" in hit) || origin === undefined) return date(hit.x);
  const whole = Math.floor(hit.x);
  const fraction = (hit.x - whole).toFixed(6);
  const time = date(origin + whole + (fraction.startsWith("1") ? 1 : 0));
  return time === "—" ? time : time + fraction.slice(1).replace(/\.?0+$/, "");
}

function coordinate(min: number, max: number, fraction: number, log: boolean) {
  const value = min * (1 - fraction) + max * fraction;
  return log ? 10 ** value : value;
}

function sameView(query: HoverQuery, view: Geometry) {
  return (
    query.width === view.width &&
    query.height === view.height &&
    query.logX === view.logX &&
    query.logY === view.logY &&
    query.bounds.every((n, i) => n === view.bounds[i])
  );
}

function describe(
  plot: Plot,
  hidden: readonly string[],
  fit?: FitResult | null,
) {
  const columns = new Map(
    plot.columns.map((column) => ["root." + column.name, column]),
  );
  const off = new Set(hidden);
  const traces = plot.graph.traces.filter((trace) => !off.has(trace.id));
  const paths: [Trace["x"], Trace["y"]][] = traces.map((t) => [t.x, t.y]);
  const bars = plot.graph.axes.bars;
  const counts = bars?.kind === "histogram" || bars?.kind === "count";
  const units = new Set(traces.map((t) => columns.get(t.y)?.unit));
  return {
    traces,
    paths,
    fit: bars || fit?.preview ? null : fit,
    fitted: traces.findIndex((trace) => trace.id === fit?.series),
    columns,
    x: columns.get("root." + plot.selection.x),
    bars,
    counts,
    categories: bars && bars.kind !== "histogram" ? bars.labels : undefined,
    unit: !counts && units.size === 1 ? units.values().next().value : null,
    origin: plot.graph.axes.xTimeOrigin,
    elapsed: plot.selection.elapsed,
  };
}

function Tooltip({
  reading,
  info,
  pinned,
}: {
  reading: Reading;
  info: ReturnType<typeof describe>;
  pinned: boolean;
}) {
  const { left, top, hits, options } = reading;
  const { traces, columns, x, unit, origin, elapsed, categories, counts } =
    info;
  const card = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const node = card.current;
    const parent = node?.parentElement;
    if (!node || !parent) return;
    // A pinned list may be taller than the page. Only that list should
    // accept scrolling. Other tips leave pointer events on the plot.
    node.style.pointerEvents =
      pinned && node.scrollHeight > node.clientHeight ? "auto" : "";
    const horizontal = left + options.x;
    const vertical = top + options.y;
    const beside =
      horizontal + node.offsetWidth + 14 < parent.clientWidth
        ? horizontal + 12
        : horizontal - node.offsetWidth - 12;
    node.style.left = String(Math.max(2, beside)) + "px";
    node.style.top =
      String(
        Math.max(
          2,
          Math.min(
            vertical - node.offsetHeight / 2,
            parent.clientHeight - node.offsetHeight - 2,
          ),
        ),
      ) + "px";
  }, [left, top, options, hits, pinned]);
  if (!hits.length) {
    const [x0, x1, y0, y1] = options.bounds;
    const vx = coordinate(x0, x1, options.x / options.width, options.logX);
    const vy = coordinate(y0, y1, 1 - options.y / options.height, options.logY);
    return (
      <div class="plot-cursor" style={{ left: left + 4, top: top + 4 }}>
        x ={" "}
        {categories
          ? categories[Math.round(vx)]
          : origin !== undefined
            ? date(origin + vx)
            : number(vx)}
        {elapsed ? " s" : x?.unit && " " + x.unit} · y = {number(vy)}
        {unit && " " + unit}
      </div>
    );
  }
  return (
    <>
      {hits
        .filter(
          (hit) =>
            hit.px >= 0 &&
            hit.px <= options.width &&
            hit.py >= 0 &&
            hit.py <= options.height,
        )
        .map((hit) => (
          <span
            key={"model" in hit ? "fit" : hit.series}
            class="plot-highlight"
            aria-hidden="true"
            style={{
              left: left + hit.px,
              top: top + hit.py,
              backgroundColor:
                "model" in hit ? fitColor : traces[hit.series]?.style.color,
            }}
          />
        ))}
      <div
        ref={card}
        class={pinned ? "plot-tip pinned" : "plot-tip"}
        role="tooltip"
      >
        {hits.map((hit) => {
          const trace = traces[hit.series];
          if (!trace) return null;
          const y = counts ? undefined : columns.get(trace.y);
          const label =
            "model" in hit
              ? hit.model
              : y?.label && y.label !== trace.id
                ? y.label + " (" + trace.id + ")"
                : trace.id;
          return (
            <div
              key={"model" in hit ? "fit" : hit.series}
              class="plot-value"
              style={{
                borderColor: "model" in hit ? fitColor : trace.style.color,
              }}
            >
              <strong>{label}</strong>{" "}
              {!info.bars && "index" in hit && <small>point {hit.index}</small>}
              <div>
                {x?.label || "x"} ={" "}
                {categories
                  ? categories[hit.x]
                  : x?.type === "datetime"
                    ? elapsed && x.origin !== undefined
                      ? number("model" in hit ? hit.x : hit.x - x.origin) +
                        " s (" +
                        timestamp(hit, x.origin) +
                        ")"
                      : timestamp(hit, x.origin)
                    : number(hit.x) + (x?.unit ? " " + x.unit : "")}
              </div>
              <div>
                y = {number(hit.y)}
                {y?.unit && " " + y.unit}
              </div>
            </div>
          );
        })}
      </div>
    </>
  );
}

export function Hover(props: Props) {
  const { canvas, plot, hidden, unified, fit } = props;
  const layer = useRef<HTMLDivElement>(null);
  const handlers = useRef(props);
  const refresh = useRef<() => void>();
  const current = useSignal<Reading | null>(null);
  const pins = useSignal<Reading[]>([]);
  const error = useSignal("");
  const info = useMemo(() => describe(plot, hidden, fit), [plot, hidden, fit]);

  useLayoutEffect(() => {
    handlers.current = props;
  }, [props]);
  useLayoutEffect(() => {
    const events = new AbortController();
    const { signal } = events;
    const { paths, traces } = info;
    const datetime = info.x?.type === "datetime";
    let pointer: MouseEvent | null = null;
    let start: MouseEvent | null = null;
    let latest: Request | null = null;
    let running = false;
    let generation = 0;
    const waiting: Request[] = [];
    const leave = () => {
      pointer = null;
      latest = null;
      if (!waiting.at(-1)?.pin) waiting.pop();
      current.value = null;
    };
    const clear = () => {
      generation++;
      leave();
      pins.value = [];
      error.value = "";
      waiting.length = 0;
    };
    clear();

    // A move supersedes earlier moves. Clicks remain queued until their
    // original points arrive, even if the pointer has since moved away.
    async function flush() {
      if (running) return;
      running = true;
      while (waiting.length) {
        const version = generation;
        const request = waiting.shift();
        if (!request) break;
        const { options } = request;
        let hits: Hit[];
        try {
          hits = await handlers.current.query(paths, options);
        } catch {
          if (request === latest) current.value = null;
          continue;
        }
        if (
          signal.aborted ||
          version !== generation ||
          (request !== latest && !request.pin)
        )
          continue;
        const view = handlers.current.geometry();
        const box = layer.current?.getBoundingClientRect();
        if (!box || !view || !sameView(options, view)) continue;
        const result = {
          options,
          hits:
            info.fit && info.fitted >= 0
              ? withFit(hits, options, info.fit, info.fitted)
              : hits,
          left: view.left - box.left,
          top: view.top - box.top,
        };
        if (request.pin && result.hits.length)
          pins.value = [...pins.peek(), result];
        else if (request === latest) current.value = result;
      }
      running = false;
    }

    function read(event: MouseEvent, pin = false) {
      const view = handlers.current.geometry();
      if (!view || !paths.length || view.width <= 0 || view.height <= 0) {
        leave();
        return;
      }
      const { left, top, ...ranges } = view;
      const x = event.clientX - left;
      const y = event.clientY - top;
      if (x < 0 || y < 0 || x > view.width || y > view.height) {
        leave();
        return;
      }
      pointer = event;
      const options = { ...ranges, x, y, unified: handlers.current.unified };
      const shown = current.peek();
      if (
        pin &&
        shown?.hits.length &&
        shown.options.x === x &&
        shown.options.y === y &&
        sameView(shown.options, view)
      ) {
        pins.value = [...pins.peek(), shown];
        leave();
        return;
      }
      const last = waiting.at(-1);
      if (last && !last.pin) waiting.pop();
      latest = { options, pin };
      waiting.push(latest);
      current.value = null;
      void flush();
    }

    refresh.current = () => {
      if (pointer) read(pointer);
    };
    canvas.addEventListener(
      "pointermove",
      (event) => {
        if (event.buttons || event.pointerType === "touch") {
          leave();
          return;
        }
        read(event);
      },
      { signal },
    );
    canvas.addEventListener(
      "pointerdown",
      (event) => {
        start = event;
      },
      { signal },
    );
    canvas.addEventListener(
      "click",
      (event) => {
        const dragged =
          start &&
          (Math.abs(event.clientX - start.clientX) >= 4 ||
            Math.abs(event.clientY - start.clientY) >= 4);
        start = null;
        if (
          dragged ||
          event.detail > 1 ||
          event.button !== 0 ||
          canvas.classList.contains("pan")
        )
          return;
        read(event, true);
      },
      { signal },
    );
    canvas.addEventListener("pointerleave", leave, { signal });
    canvas.addEventListener("pointercancel", leave, { signal });
    // Navigation consumes wheel events only inside the plot.
    canvas.addEventListener(
      "wheel",
      (event) => {
        if (event.defaultPrevented) clear();
      },
      { signal },
    );
    window.addEventListener("blur", leave, { signal });
    window.addEventListener(
      "keydown",
      (event) => {
        if (
          event.defaultPrevented ||
          event.isComposing ||
          event.repeat ||
          event.altKey ||
          document.querySelector("dialog[open]") ||
          (event.target instanceof HTMLElement &&
            (event.target.isContentEditable ||
              event.target.closest("input, textarea, select, dialog")))
        )
          return;
        if (event.key === "Escape") clear();
        else if (
          !event.ctrlKey &&
          !event.metaKey &&
          event.key.toLowerCase() === "h"
        ) {
          event.preventDefault();
          handlers.current.onMode(!handlers.current.unified);
        } else if (
          (event.ctrlKey || event.metaKey) &&
          event.key.toLowerCase() === "c" &&
          !window.getSelection()?.toString() &&
          "clipboard" in navigator
        ) {
          const shown = current.peek();
          const reading = shown?.hits.length ? shown : pins.peek().at(-1);
          if (!reading) return;
          event.preventDefault();
          const text = reading.hits
            .map((hit) =>
              [
                "model" in hit ? hit.model : traces[hit.series]?.id,
                info.categories?.[hit.x] ??
                  (datetime ? timestamp(hit, info.x?.origin) : raw(hit.x)),
                raw(hit.y),
                ...("index" in hit ? [hit.index] : []),
              ].join("\t"),
            )
            .join("\n");
          error.value = "";
          void navigator.clipboard.writeText(text).catch(() => {
            if (!signal.aborted) error.value = "Could not copy values.";
          });
        }
      },
      { signal },
    );
    return () => {
      latest = null;
      waiting.length = 0;
      events.abort();
    };
  }, [canvas, info, current, pins, error]);
  useLayoutEffect(() => {
    refresh.current?.();
  }, [unified]);
  return (
    <div class="plot-hover" ref={layer}>
      {error.value && (
        <span class="plot-cursor" role="status">
          {error.value}
        </span>
      )}
      {pins.value.map((reading, i) => (
        <Tooltip key={i} reading={reading} info={info} pinned />
      ))}
      {current.value && (
        <Tooltip reading={current.value} info={info} pinned={false} />
      )}
    </div>
  );
}
