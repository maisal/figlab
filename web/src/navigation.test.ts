// @vitest-environment happy-dom
import { h, render } from "preact";
import { afterEach, expect, it, vi } from "vitest";
import { Painter } from "./canvas";
import { Legend } from "./legend";
import type { Trace } from "./graph";
import { Navigation, type Bounds } from "./navigation";

const full: Bounds = [0, 8, 0, 4];
const zoom: Bounds = [2, 6, 1, 3];
const data = new DataView(new ArrayBuffer(0));

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function setup(initial: Bounds | null = null) {
  const canvas = document.createElement("canvas");
  const ctx = {
    drawImage: vi.fn(),
    save: vi.fn(),
    restore: vi.fn(),
    beginPath: vi.fn(),
    rect: vi.fn(),
    clip: vi.fn(),
    fillRect: vi.fn(),
    strokeRect: vi.fn(),
  };
  Object.defineProperty(canvas, "getContext", { value: () => ctx });
  canvas.width = 400;
  canvas.height = 200;
  vi.stubGlobal("devicePixelRatio", 2);
  const rect = new DOMRect(20, 30, 200, 100);
  vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue(rect);
  const painter = new Painter();
  const paint = vi
    .spyOn(painter, "paint")
    .mockReturnValue({ x: 40, y: 20, width: 320, height: 160 });
  const request = vi.fn<(bounds: Bounds | null) => void>();
  let next: FrameRequestCallback | undefined;
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => {
    expect(next).toBeUndefined();
    next = cb;
    return 1;
  });
  vi.stubGlobal("cancelAnimationFrame", () => {
    next = undefined;
  });
  function tick() {
    const cb = next;
    next = undefined;
    cb?.(1);
  }
  const onLog = vi.fn<(axis: "x" | "y") => void>();
  const nav = new Navigation(canvas, request, painter, initial, onLog);
  tick();
  expect(request).toHaveBeenCalledExactlyOnceWith(initial);
  request.mockClear();
  const pointer = (type: string, clientX: number, clientY: number) =>
    canvas.dispatchEvent(
      new PointerEvent(type, { pointerId: 1, button: 0, clientX, clientY }),
    );
  return { canvas, ctx, request, nav, tick, paint, pointer, rect, onLog };
}

it("zooms a rectangle in either direction and moves late frames before reset", () => {
  const { canvas, ctx, request, nav, tick, paint, pointer } = setup();
  try {
    nav.paint(data, full, null);
    const layers = paint.mock.calls[0]?.[2];
    pointer("pointerdown", 160, 100);
    pointer("pointermove", 80, 60);
    tick();
    expect(request).not.toHaveBeenCalled();
    expect(ctx.strokeRect).toHaveBeenCalledWith(280, 140, -160, -80);
    pointer("pointerup", 80, 60);
    tick();
    expect(request).toHaveBeenCalledExactlyOnceWith(zoom);
    nav.paint(data, full, null);
    expect(ctx.drawImage).toHaveBeenNthCalledWith(
      ctx.drawImage.mock.calls.length - 1,
      layers?.axes,
      0,
      0,
    );
    expect(ctx.drawImage).toHaveBeenLastCalledWith(
      layers?.series,
      120,
      60,
      160,
      80,
      40,
      20,
      320,
      160,
    );
    canvas.dispatchEvent(
      new MouseEvent("dblclick", { clientX: 120, clientY: 80 }),
    );
    tick();
    expect(request).toHaveBeenLastCalledWith(null);
    nav.paint(data, zoom, zoom);
    expect(ctx.drawImage).toHaveBeenLastCalledWith(
      layers?.series,
      40,
      20,
      320,
      160,
      120,
      60,
      160,
      80,
    );
    nav.paint(data, full, null);
    expect(ctx.drawImage).toHaveBeenLastCalledWith(layers?.series, 0, 0);
  } finally {
    nav.dispose();
  }
});

it("anchors coalesced wheel and pinch gestures on the cursor and ignores margins", () => {
  const { canvas, request, nav, tick, ctx } = setup();
  const wheel = (clientX: number, ctrlKey = false) => {
    // happy-dom omits mouse coordinates from WheelEvent.
    const mouse = new MouseEvent("wheel", {
      clientX,
      clientY: 100,
      ctrlKey,
      cancelable: true,
    });
    return canvas.dispatchEvent(
      Object.assign(mouse, { deltaY: -30, deltaMode: 0 }),
    );
  };
  try {
    expect(wheel(80)).toBe(true);
    nav.paint(data, full);
    expect(wheel(30)).toBe(true);
    expect(wheel(80)).toBe(false);
    const first = nav.ranges;
    if (!first) throw new Error("No zoom");
    expect(wheel(80, true)).toBe(false);
    tick();
    expect(request).toHaveBeenCalledOnce();
    const view = nav.ranges;
    expect(view[0]).toBeGreaterThan(first[0]);
    expect(view[0] + (view[1] - view[0]) * 0.25).toBeCloseTo(2);
    expect(view[2] + (view[3] - view[2]) * 0.25).toBeCloseTo(1);
    expect(ctx.rect).toHaveBeenLastCalledWith(40, 20, 320, 160);
  } finally {
    nav.dispose();
  }
});

it("pans with Space, preserves the view across a resize and releases event handlers", () => {
  const { canvas, request, nav, tick, pointer, rect, paint } = setup(zoom);
  nav.paint(data, zoom, zoom);
  window.dispatchEvent(new KeyboardEvent("keydown", { code: "Space" }));
  pointer("pointerdown", 120, 80);
  pointer("pointermove", 140, 90);
  pointer("pointermove", 160, 100);
  tick();
  pointer("pointerup", 160, 100);
  window.dispatchEvent(new KeyboardEvent("keyup", { code: "Space" }));
  tick();
  expect(request).toHaveBeenCalledExactlyOnceWith([1, 5, 1.5, 3.5]);
  rect.width = 320;
  window.dispatchEvent(new Event("resize"));
  tick();
  expect(request).toHaveBeenCalledTimes(2);
  expect(request).toHaveBeenLastCalledWith([1, 5, 1.5, 3.5]);
  nav.reset();
  nav.dispose();
  canvas.dispatchEvent(
    new WheelEvent("wheel", { clientX: 100, clientY: 80, deltaY: 40 }),
  );
  window.dispatchEvent(new Event("resize"));
  nav.paint(data, full, null);
  tick();
  expect(paint).toHaveBeenCalledOnce();
  expect(request).toHaveBeenCalledTimes(2);
});

it("discards invalid bounds, a small drag and cancelled selection", () => {
  const { nav, tick, pointer, request, paint } = setup();
  try {
    nav.paint(data, [0, 0, 0, 1]);
    nav.paint(data, [0, 1, 0, NaN]);
    expect(paint).not.toHaveBeenCalled();
    nav.paint(data, full);
    pointer("pointerdown", 80, 60);
    pointer("pointerup", 81, 61);
    pointer("pointerdown", 80, 60);
    pointer("pointermove", 160, 100);
    pointer("pointercancel", 160, 100);
    pointer("pointerup", 160, 100);
    tick();
    expect(nav.ranges).toBeNull();
    expect(request).not.toHaveBeenCalled();
  } finally {
    nav.dispose();
  }
});

it("zooms finite extremes even when their span overflows", () => {
  const { nav, tick, pointer, request } = setup();
  try {
    nav.paint(data, [-1e308, 1e308, -1e308, 1e308], null);
    pointer("pointerdown", 80, 60);
    pointer("pointerup", 160, 100);
    tick();
    expect(request).toHaveBeenCalledExactlyOnceWith([
      -5e307, 5e307, -5e307, 5e307,
    ]);
  } finally {
    nav.dispose();
  }
});

it("toggles the axis under the pointer on L, including tick labels at DPR 2", () => {
  const { pointer, nav, onLog } = setup();
  const press = (options: KeyboardEventInit = {}) =>
    window.dispatchEvent(
      new KeyboardEvent("keydown", { key: "l", cancelable: true, ...options }),
    );
  try {
    pointer("pointermove", 120, 120);
    expect(press()).toBe(true);
    nav.paint(data, full, null);
    expect(press()).toBe(false);
    pointer("pointermove", 34, 80);
    expect(press({ key: "L", shiftKey: true })).toBe(false);
    pointer("pointermove", 43, 119);
    press();
    pointer("pointermove", 41, 117);
    press();
    expect(onLog.mock.calls).toEqual([["x"], ["y"], ["x"], ["y"]]);
    pointer("pointermove", 120, 80);
    expect(press()).toBe(true);
    pointer("pointermove", 120, 125);
    for (const key of [
      "ctrlKey",
      "metaKey",
      "altKey",
      "repeat",
      "isComposing",
    ]) {
      expect(press({ [key]: true })).toBe(true);
    }
    const input = document.createElement("input");
    document.body.append(input);
    input.dispatchEvent(
      new KeyboardEvent("keydown", { key: "l", bubbles: true }),
    );
    input.remove();
    pointer("pointerleave", 120, 130);
    expect(press()).toBe(true);
    pointer("pointerdown", 120, 80);
    pointer("pointermove", 120, 120);
    expect(press()).toBe(true);
    expect(onLog).toHaveBeenCalledTimes(4);
  } finally {
    nav.dispose();
  }
});

it("keeps legend labels through toggles, isolation and restoring all traces", () => {
  const traces: Trace[] = ["one", "two", "three"].map((id) => ({
    id,
    type: "xy",
    x: "root.time",
    y: `root.${id}`,
    xAxis: "bottom",
    yAxis: "left",
    style: { mode: "line", color: "#1f77b4", width: "1pt", dash: "solid" },
  }));
  const root = document.createElement("div");
  function update(hidden: string[]) {
    render(h(Legend, { traces, hidden, onChange: update }), root);
  }
  const state = () =>
    [...root.querySelectorAll("button")].map((button) => [
      button.textContent,
      button.getAttribute("aria-pressed"),
    ]);
  try {
    update([]);
    const buttons = root.querySelectorAll("button");
    const first = buttons.item(0);
    const second = buttons.item(1);
    const all = state();
    expect(all).toEqual([
      ["one", "true"],
      ["two", "true"],
      ["three", "true"],
    ]);
    first.click();
    expect(state()).toEqual([
      ["one", "false"],
      ["two", "true"],
      ["three", "true"],
    ]);
    function double(button: HTMLButtonElement) {
      button.dispatchEvent(new MouseEvent("click", { detail: 1 }));
      button.dispatchEvent(new MouseEvent("click", { detail: 2 }));
      button.dispatchEvent(new MouseEvent("dblclick", { detail: 2 }));
    }
    double(second);
    expect(state()).toEqual([
      ["one", "false"],
      ["two", "true"],
      ["three", "false"],
    ]);
    double(second);
    expect(state()).toEqual(all);
    double(first);
    double(second);
    expect(state()).toEqual([
      ["one", "false"],
      ["two", "true"],
      ["three", "false"],
    ]);
    second.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", shiftKey: true }),
    );
    expect(state()).toEqual(all);
    second.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", shiftKey: true }),
    );
    expect(state()).toEqual([
      ["one", "false"],
      ["two", "true"],
      ["three", "false"],
    ]);
  } finally {
    render(null, root);
  }
});

it("pans over the plot after a button click but leaves editable fields alone", () => {
  const { request, nav, tick, pointer } = setup(zoom);
  const button = document.createElement("button");
  const text = document.createElement("input");
  document.body.append(button, text);
  const space = (node: Element) =>
    node.dispatchEvent(
      new KeyboardEvent("keydown", {
        code: "Space",
        bubbles: true,
        cancelable: true,
      }),
    );
  try {
    nav.paint(data, zoom, zoom);
    expect(space(button)).toBe(true);
    pointer("pointermove", 120, 80);
    expect(space(text)).toBe(true);
    text.type = "checkbox";
    expect(space(text)).toBe(false);
    pointer("pointerleave", 240, 100);
    const release = new KeyboardEvent("keyup", {
      code: "Space",
      bubbles: true,
      cancelable: true,
    });
    expect(text.dispatchEvent(release)).toBe(false);
    pointer("pointermove", 120, 80);
    expect(space(button)).toBe(false);
    pointer("pointerdown", 120, 80);
    pointer("pointermove", 160, 100);
    pointer("pointerup", 160, 100);
    window.dispatchEvent(new KeyboardEvent("keyup", { code: "Space" }));
    tick();
    expect(request).toHaveBeenCalledExactlyOnceWith([1, 5, 1.5, 3.5]);
  } finally {
    nav.dispose();
    button.remove();
    text.remove();
  }
});

it("resets to the saved window and can return to automatic ranges", () => {
  const { nav, tick, request } = setup(zoom);
  try {
    nav.reset(true);
    tick();
    expect(request).toHaveBeenLastCalledWith(null);
    nav.reset();
    tick();
    expect(request).toHaveBeenLastCalledWith(zoom);
  } finally {
    nav.dispose();
  }
});
