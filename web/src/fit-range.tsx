import { useLayoutEffect, useRef } from "preact/hooks";
import { useSignal } from "@preact/signals";
import type { Navigation } from "./navigation";
import "./fit-range.css";

export type Interval = [number, number];
type Geometry = NonNullable<ReturnType<Navigation["geometry"]>> & {
  logX: boolean;
};
type Props = {
  canvas: HTMLCanvasElement;
  geometry: () => Geometry | null;
  frame: number;
  range: Interval | null;
  onRange: (range: Interval) => void;
};

export function dataX(x: number, log: boolean) {
  return log
    ? Math.min(Number.MAX_VALUE, Math.max(Number.MIN_VALUE, 10 ** x))
    : x;
}

const clamp = (x: number) => Math.max(0, Math.min(x, 1));

function handlePosition(x: number, view: Geometry) {
  const [lo, hi] = view.bounds;
  const value = view.logX ? (x > 0 ? Math.log10(x) : -Infinity) : x;
  const span = hi - lo;
  return clamp(
    Number.isFinite(span)
      ? (value - lo) / span
      : (value / 2 - lo / 2) / (hi / 2 - lo / 2),
  );
}

/** The band is local to the canvas. Commit only a completed drag. */
export function FitRange(props: Props) {
  const { canvas, geometry, range, onRange } = props;
  const drag = useRef<{
    id: number;
    anchor: number;
    start: number;
    view: Geometry;
    edgeX: number | null;
  } | null>(null);
  const draft = useSignal<Interval | null>(null);

  useLayoutEffect(() => {
    let held = false;
    let fitClick = false;
    const controller = new AbortController();
    const { signal } = controller;
    const release = () => {
      held = false;
      canvas.classList.remove("fit-select");
    };
    const cancel = () => {
      const active = drag.current;
      drag.current = null;
      if (active && canvas.hasPointerCapture(active.id))
        canvas.releasePointerCapture(active.id);
      draft.value = null;
    };
    const at = (x: number, view: Geometry) => {
      const [lo, hi] = view.bounds;
      const t = clamp((x - view.left) / view.width);
      return dataX(
        Number.isFinite(hi - lo) ? lo + (hi - lo) * t : lo * (1 - t) + hi * t,
        view.logX,
      );
    };
    const move = (event: PointerEvent) => {
      const active = drag.current;
      if (!active || active.id !== event.pointerId) return;
      const { anchor, view } = active;
      const delta = event.clientX - active.start;
      const x = at(
        active.edgeX === null ? event.clientX : active.edgeX + delta,
        view,
      );
      draft.value = x < anchor ? [x, anchor] : [anchor, x];
    };
    window.addEventListener(
      "keydown",
      (e) => {
        if (e.key === "Escape") {
          cancel();
          release();
        }
        if (
          e.key.toLowerCase() !== "f" ||
          e.ctrlKey ||
          e.metaKey ||
          e.altKey ||
          document.querySelector("dialog[open]") ||
          (e.target instanceof HTMLElement &&
            (e.target.isContentEditable ||
              e.target.closest("input,select,textarea")))
        )
          return;
        held = true;
        canvas.classList.add("fit-select");
      },
      { signal },
    );
    window.addEventListener(
      "keyup",
      (e) => {
        if (e.key.toLowerCase() === "f") release();
      },
      { signal },
    );
    window.addEventListener(
      "blur",
      () => {
        release();
        cancel();
      },
      { signal },
    );
    canvas.addEventListener(
      "pointerdown",
      (event) => {
        fitClick = false;
        if (!held || event.button !== 0 || drag.current) return;
        const view = geometry();
        if (
          !view ||
          event.clientX < view.left ||
          event.clientX > view.left + view.width ||
          event.clientY < view.top ||
          event.clientY > view.top + view.height
        )
          return;
        event.stopImmediatePropagation();
        event.preventDefault();
        fitClick = true;
        canvas.focus({ preventScroll: true });
        canvas.setPointerCapture(event.pointerId);
        drag.current = {
          id: event.pointerId,
          anchor: at(event.clientX, view),
          start: event.clientX,
          view,
          edgeX: null,
        };
        move(event);
      },
      { capture: true, signal },
    );
    // Pointer capture can send a click to the canvas after either gesture.
    // Hover never saw the press, so it cannot tell this click from a pin.
    const stopFitClick = (event: MouseEvent) => {
      if (fitClick) event.stopImmediatePropagation();
    };
    canvas.addEventListener("click", stopFitClick, { capture: true, signal });
    canvas.addEventListener("dblclick", stopFitClick, {
      capture: true,
      signal,
    });
    canvas.addEventListener("pointermove", move, { signal });
    canvas.addEventListener(
      "wheel",
      (e) => {
        if (!drag.current) return;
        e.preventDefault();
        e.stopImmediatePropagation();
      },
      { signal, capture: true, passive: false },
    );
    canvas.addEventListener(
      "pointerup",
      (event) => {
        const active = drag.current;
        if (!active || active.id !== event.pointerId) return;
        fitClick = true;
        move(event);
        const next = draft.peek();
        cancel();
        if (
          next &&
          next[1] > next[0] &&
          (active.edgeX === null
            ? Math.abs(event.clientX - active.start) >= 4
            : event.clientX !== active.start)
        )
          onRange(next);
      },
      { signal },
    );
    canvas.addEventListener("pointercancel", cancel, { signal });
    canvas.addEventListener("lostpointercapture", cancel, { signal });
    return () => {
      controller.abort();
      release();
      cancel();
    };
  }, [canvas, geometry, draft, onRange]);

  const current = draft.value ?? range;
  const view = geometry();
  const parent = canvas.parentElement?.getBoundingClientRect();
  if (!view || !current || !parent) return null;
  const left = handlePosition(current[0], view);
  const right = handlePosition(current[1], view);
  if (right === 0 || left === 1) return null;
  return (
    <div
      class="fit-band"
      style={{
        left: view.left - parent.left + left * view.width,
        width: (right - left) * view.width,
        top: view.top - parent.top,
        height: view.height,
      }}
    >
      {([0, 1] as const).map((index) => (
        <button
          key={index}
          type="button"
          aria-label={index ? "Fit range end" : "Fit range start"}
          title="Drag to adjust the fit range or use the arrow keys"
          onPointerDown={(event) => {
            if (event.button !== 0 || drag.current) return;
            event.preventDefault();
            canvas.setPointerCapture(event.pointerId);
            drag.current = {
              id: event.pointerId,
              anchor: current[index ? 0 : 1],
              start: event.clientX,
              view,
              edgeX: view.left + (index ? right : left) * view.width,
            };
          }}
          onKeyDown={(event) => {
            if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
            event.preventDefault();
            const [a, b] = view.bounds;
            const t = clamp(
              (index ? right : left) +
                (event.key === "ArrowLeft" ? -0.01 : 0.01),
            );
            const x = dataX(a * (1 - t) + b * t, view.logX);
            const next: Interval = index ? [current[0], x] : [x, current[1]];
            if (next[0] < next[1]) onRange(next);
          }}
        />
      ))}
    </div>
  );
}
