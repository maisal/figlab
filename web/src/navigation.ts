import { Painter, type PlotRect } from "./canvas";
import "./navigation.css";

/** Plot coordinates in x min, x max, y min, y max order. */
export type Bounds = [number, number, number, number];
type Point = { x: number; y: number };
type Drag = {
  id: number;
  pan: boolean;
  bounds: Bounds;
  plot: PlotRect;
  start: Point;
  end: Point;
};

function valid(bounds: Bounds) {
  return (
    bounds[0] < bounds[1] &&
    bounds[2] < bounds[3] &&
    bounds.every(Number.isFinite)
  );
}

// Opposite finite endpoints can have a span larger than Number.MAX_VALUE.
function along(a: number, b: number, factor: number) {
  const span = b - a;
  return Number.isFinite(span)
    ? a + span * factor
    : a * (1 - factor) + b * factor;
}

function fractionOf(a: number, b: number, lo: number, hi: number) {
  const span = hi - lo;
  return Number.isFinite(span)
    ? (b - a) / span
    : (b / 2 - a / 2) / (hi / 2 - lo / 2);
}

function project(box: PlotRect, range: Bounds, [x0, x1, y0, y1]: Bounds) {
  const [left, right, bottom, top] = range;
  return {
    x: box.x + fractionOf(left, x0, left, right) * box.width,
    y: box.y + fractionOf(y1, top, bottom, top) * box.height,
    width: fractionOf(x0, x1, left, right) * box.width,
    height: fractionOf(y0, y1, bottom, top) * box.height,
  };
}

// Move only the shared part of the two views. The resulting source and
// destination rectangles fit the plot even for a very large zoom factor.
function composite(
  ctx: CanvasRenderingContext2D,
  series: HTMLCanvasElement,
  plot: PlotRect,
  from: Bounds,
  to: Bounds,
) {
  if (from.every((v, i) => v === to[i])) {
    ctx.drawImage(series, 0, 0);
    return;
  }
  const overlap: Bounds = [
    Math.max(from[0], to[0]),
    Math.min(from[1], to[1]),
    Math.max(from[2], to[2]),
    Math.min(from[3], to[3]),
  ];
  if (!valid(overlap)) return;
  const a = project(plot, from, overlap);
  const b = project(plot, to, overlap);
  ctx.drawImage(
    series,
    a.x,
    a.y,
    a.width,
    a.height,
    b.x,
    b.y,
    b.width,
    b.height,
  );
}

function fraction(event: MouseEvent, box: PlotRect) {
  return {
    x: (event.clientX - box.x) / box.width,
    y: (event.clientY - box.y) / box.height,
  };
}
const inside = ({ x, y }: Point) => x >= 0 && y >= 0 && x <= 1 && y <= 1;
const clamp = (n: number) => Math.max(0, Math.min(1, n));

// A change of scale can replace the controller under a stationary pointer.
// Keep only the last position on this canvas, never the event or controller.
const pointers = new WeakMap<HTMLCanvasElement, Point>();

/** One plot. The caller serializes exact draws and delivers each reply to paint. */
export class Navigation {
  private readonly layers = {
    axes: document.createElement("canvas"),
    series: document.createElement("canvas"),
  };
  private readonly events = new AbortController();
  private readonly observer: ResizeObserver;
  private desired: Bounds | null;
  private automatic: Bounds | null = null;
  private exact: Bounds | null = null;
  private plot: PlotRect | null = null;
  private drag: Drag | null = null;
  private space = false;
  private frame: number | null = null;
  private pending = false;
  private size = "";

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly request: (ranges: Bounds | null) => void,
    private readonly painter = new Painter(),
    private readonly initial: Bounds | null = null,
    private readonly onLog?: (axis: "x" | "y") => void,
    private readonly onCategoryError?: (
      reason: "a coordinate range" | "fitting",
    ) => void,
  ) {
    this.desired = initial && valid(initial) ? [...initial] : null;
    const options = { signal: this.events.signal };
    canvas.classList.add("plot-navigation");
    canvas.addEventListener("wheel", this.wheel, {
      ...options,
      passive: false,
    });
    canvas.addEventListener("pointerdown", this.start, options);
    canvas.addEventListener("pointermove", this.move, options);
    canvas.addEventListener("pointerleave", this.leave, options);
    canvas.addEventListener("pointerup", this.finish, options);
    canvas.addEventListener("pointercancel", this.cancel, options);
    canvas.addEventListener("lostpointercapture", this.cancel, options);
    canvas.addEventListener("dblclick", this.doubleClick, options);
    window.addEventListener("keydown", this.key, options);
    window.addEventListener("keyup", this.key, options);
    window.addEventListener("blur", this.blur, options);
    window.addEventListener("resize", this.resize, options);
    this.observer = new ResizeObserver(this.resize);
    this.observer.observe(canvas);
    this.watchResolution();
  }

  // A move to another display can change DPR without changing the CSS size.
  private watchResolution = () => {
    window
      .matchMedia("(resolution: " + String(devicePixelRatio) + "dppx)")
      .addEventListener("change", this.watchResolution, {
        once: true,
        signal: this.events.signal,
      });
    this.resize();
  };

  get ranges(): Bounds | null {
    return this.desired && [...this.desired];
  }

  /** Hit testing uses the same CSS rectangle as gestures. */
  geometry() {
    const box = this.clientPlot();
    const bounds = this.ranges ?? this.automatic;
    if (!bounds || !box || this.drag || box.width <= 0 || box.height <= 0)
      return null;
    return {
      left: box.x,
      top: box.y,
      width: box.width,
      height: box.height,
      bounds,
    };
  }

  /** Read the borrowed wasm data now. A late reply gets the current transform. */
  paint(data: DataView, effective: Bounds, requested?: Bounds | null) {
    if (this.events.signal.aborted || !valid(effective)) return;
    if (
      requested === null ||
      (requested === undefined && !this.desired && !this.automatic)
    )
      this.automatic = [...effective];
    if (!this.desired && !this.automatic) return;
    this.plot = this.painter.paint(this.canvas, data, this.layers);
    this.exact = [...effective];
    this.draw();
  }

  reset(automatic = false) {
    this.stop();
    this.desired =
      !automatic && this.initial && valid(this.initial)
        ? [...this.initial]
        : null;
    this.schedule(true);
  }

  dispose() {
    this.events.abort();
    this.observer.disconnect();
    this.stop();
    if (this.frame !== null) cancelAnimationFrame(this.frame);
    this.canvas.classList.remove("plot-navigation", "pan", "panning");
  }

  private resize = () => {
    const { width, height } = this.canvas.getBoundingClientRect();
    const size = [width, height, devicePixelRatio].join("/");
    if (size === this.size) return;
    this.size = size;
    if (width > 0 && height > 0) this.schedule(true);
  };

  private schedule(request: boolean) {
    if (this.events.signal.aborted) return;
    this.pending ||= request;
    if (this.frame !== null) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = null;
      this.draw();
      if (this.pending) {
        this.pending = false;
        this.request(this.ranges);
      }
    });
  }

  private draw() {
    const { plot, exact, drag } = this;
    const target = this.desired ?? this.automatic;
    if (!plot || !exact || !target) return;
    const ctx = this.canvas.getContext("2d");
    if (!ctx) throw new Error("Canvas is unavailable.");
    ctx.drawImage(this.layers.axes, 0, 0);
    ctx.save();
    ctx.beginPath();
    ctx.rect(plot.x, plot.y, plot.width, plot.height);
    ctx.clip();
    composite(ctx, this.layers.series, plot, exact, target);
    if (drag && !drag.pan) {
      const { start, end } = drag;
      const x = plot.x + start.x * plot.width;
      const y = plot.y + start.y * plot.height;
      const width = (end.x - start.x) * plot.width;
      const height = (end.y - start.y) * plot.height;
      ctx.fillStyle = "rgba(0,105,87,0.12)";
      ctx.strokeStyle = "#006957";
      ctx.lineWidth = devicePixelRatio;
      ctx.fillRect(x, y, width, height);
      ctx.strokeRect(x, y, width, height);
    }
    ctx.restore();
  }

  // Use actual backing-store ratios, including rounding at fractional DPR.
  private clientPlot() {
    const plot = this.plot;
    if (!plot) return;
    const rect = this.canvas.getBoundingClientRect();
    const sx = rect.width / this.canvas.width;
    const sy = rect.height / this.canvas.height;
    return {
      x: rect.left + plot.x * sx,
      y: rect.top + plot.y * sy,
      width: plot.width * sx,
      height: plot.height * sy,
    };
  }

  private change(bounds: Bounds) {
    const current = this.desired ?? this.automatic;
    if (!valid(bounds) || current?.every((value, i) => value === bounds[i]))
      return;
    if (this.onCategoryError) {
      this.onCategoryError("a coordinate range");
      return;
    }
    this.desired = bounds;
    this.schedule(true);
  }

  private wheel = (event: WheelEvent) => {
    const plot = this.clientPlot();
    const bounds = this.desired ?? this.automatic;
    if (!bounds || !plot || this.drag || !event.deltaY) return;
    const at = fraction(event, plot);
    if (!inside(at)) return;
    event.preventDefault();
    const unit =
      event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? plot.height : 1;
    const delta = event.deltaY * unit * (event.ctrlKey ? 0.01 : 0.002);
    const scale = Math.exp(Math.max(-1, Math.min(1, delta)));
    const [x0, x1, y0, y1] = bounds;
    const step = 1 - scale;
    this.change([
      along(x0, x1, at.x * step),
      along(x1, x0, (1 - at.x) * step),
      along(y0, y1, (1 - at.y) * step),
      along(y1, y0, at.y * step),
    ]);
  };

  private start = (event: PointerEvent) => {
    const plot = this.clientPlot();
    const bounds = this.desired ?? this.automatic;
    if (event.button !== 0 || this.drag || !plot || !bounds) return;
    const start = fraction(event, plot);
    if (!inside(start)) return;
    // The drag prevents the browser's normal focus change. Move focus
    // from the last toolbar button so Space can start the next pan.
    this.canvas.focus({ preventScroll: true });
    this.canvas.setPointerCapture(event.pointerId);
    this.drag = {
      id: event.pointerId,
      pan: this.space,
      bounds,
      plot,
      start,
      end: start,
    };
    this.canvas.classList.toggle("panning", this.space);
    event.preventDefault();
  };

  private leave = () => {
    pointers.delete(this.canvas);
  };

  private move = (event: PointerEvent) => {
    if (event.pointerType !== "touch")
      pointers.set(this.canvas, { x: event.clientX, y: event.clientY });
    const drag = this.drag;
    if (!drag || drag.id !== event.pointerId) return;
    const at = fraction(event, drag.plot);
    if (drag.pan) {
      const [x0, x1, y0, y1] = drag.bounds;
      const dx = drag.start.x - at.x;
      const dy = at.y - drag.start.y;
      this.change([
        along(x0, x1, dx),
        along(x1, x0, -dx),
        along(y0, y1, dy),
        along(y1, y0, -dy),
      ]);
    } else {
      drag.end = { x: clamp(at.x), y: clamp(at.y) };
      this.schedule(false);
    }
  };

  private finish = (event: PointerEvent) => {
    const drag = this.drag;
    if (!drag || drag.id !== event.pointerId) return;
    this.move(event);
    this.stop();
    if (drag.pan) return;
    const { start, end, plot } = drag;
    if (
      Math.abs(end.x - start.x) * plot.width < 4 ||
      Math.abs(end.y - start.y) * plot.height < 4
    )
      return;
    const [x0, x1, y0, y1] = drag.bounds;
    this.change([
      along(x0, x1, Math.min(start.x, end.x)),
      along(x0, x1, Math.max(start.x, end.x)),
      along(y1, y0, Math.max(start.y, end.y)),
      along(y1, y0, Math.min(start.y, end.y)),
    ]);
  };

  private stop() {
    const drag = this.drag;
    if (!drag) return;
    this.drag = null;
    this.canvas.classList.remove("panning");
    if (this.canvas.hasPointerCapture(drag.id))
      this.canvas.releasePointerCapture(drag.id);
    this.schedule(false);
  }

  private cancel = (event: PointerEvent) => {
    if (this.drag?.id === event.pointerId) this.stop();
  };

  private doubleClick = (event: MouseEvent) => {
    const plot = this.clientPlot();
    if (plot && inside(fraction(event, plot))) this.reset();
  };

  private logAxis() {
    const at = pointers.get(this.canvas);
    const plot = this.clientPlot();
    if (!at || !plot || plot.width <= 0 || plot.height <= 0) return;
    // Include the outer tick labels and 8 CSS pixels inside the plot.
    // At the shared corner choose the nearer axis.
    const dx = at.x - plot.x;
    const dy = plot.y + plot.height - at.y;
    const x = dx >= 0 && dx <= plot.width && dy <= 8;
    const y = dy >= 0 && dy <= plot.height && dx <= 8;
    if (x && (!y || dy <= dx)) return "x";
    if (y) return "y";
  }

  private key = (event: KeyboardEvent) => {
    if (
      this.onLog &&
      event.type === "keydown" &&
      (event.key === "l" || event.key === "L")
    ) {
      if (
        this.drag ||
        event.repeat ||
        event.defaultPrevented ||
        event.isComposing ||
        event.ctrlKey ||
        event.metaKey ||
        event.altKey ||
        (event.target instanceof HTMLElement &&
          (event.target.isContentEditable ||
            event.target.closest(
              "dialog, textarea, select, input:not([type=checkbox]):not([type=radio])",
            )))
      )
        return;
      const axis = this.logAxis();
      if (axis) {
        event.preventDefault();
        this.onLog(axis);
      }
      return;
    }
    if (
      this.onCategoryError &&
      event.type === "keydown" &&
      event.key.toLowerCase() === "f" &&
      pointers.has(this.canvas) &&
      !event.defaultPrevented &&
      !event.repeat &&
      !event.isComposing &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.altKey &&
      !document.querySelector("dialog[open]") &&
      !(
        event.target instanceof HTMLElement &&
        (event.target.isContentEditable ||
          event.target.closest("textarea, select, input"))
      )
    ) {
      event.preventDefault();
      this.onCategoryError("fitting");
      return;
    }
    if (event.code !== "Space" && event.key !== " ") return;
    const over = pointers.has(this.canvas) || this.canvas.matches(":hover");
    if (event.type === "keydown") {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        event.ctrlKey ||
        event.metaKey ||
        event.altKey ||
        document.querySelector("dialog[open]")
      )
        return;
      const node = event.target;
      if (node instanceof HTMLElement) {
        if (
          node.isContentEditable ||
          node.closest(
            "textarea, select, input:not([type=checkbox]):not([type=radio]):not([type=button])",
          )
        )
          return;
        if (!over && node.closest("input, button, [role=button], a[href]"))
          return;
      }
    }
    const releasing = event.type === "keyup" && this.space;
    this.space = event.type === "keydown";
    this.canvas.classList.toggle("pan", this.space);
    if (releasing || this.drag || over || event.target === this.canvas)
      event.preventDefault();
  };

  private blur = () => {
    this.leave();
    this.space = false;
    this.canvas.classList.remove("pan");
    this.stop();
  };
}
