// @vitest-environment happy-dom
import { render } from "preact";
import { act } from "preact/test-utils";
import { afterEach, expect, it, vi } from "vitest";
import figure from "../../tests/graph/figure.json";
import type { FitResult } from "./fit";
import type { Graph, Trace } from "./graph";
import type { Plot } from "./bridge";
import type { Bounds } from "./navigation";
import { Hover, type Hit, type HoverQuery } from "./hover";

const root = document.createElement("main");
const sample: Hit = {
  series: 0,
  index: 238,
  x: 1.98401234,
  y: 5412,
  px: 10,
  py: 20,
};

afterEach(() => {
  render(null, root);
  vi.restoreAllMocks();
});

function setup(
  hidden: string[] = [],
  calendar = false,
  elapsed = false,
  fit?: FitResult,
) {
  const canvas = document.createElement("canvas");
  const graph = structuredClone(figure) as Graph;
  const first = graph.traces[0];
  if (!first) throw new Error("Missing trace");
  graph.traces.push({
    ...first,
    id: "other",
    y: "root.other",
    style: { ...first.style, color: "#1f77b4" },
  });
  if (calendar && !elapsed) graph.axes.xTimeOrigin = -1;
  const plot: Plot = {
    graph,
    selection: { x: "time", y: ["signal", "other"], elapsed },
    summary: "",
    columns: ["time", "signal", "other"].map((name, i) => ({
      name,
      label: ["Time", "Signal", "Control"][i],
      unit: calendar && !i ? null : i ? "counts" : "ms",
      type: calendar && !i ? "datetime" : "number",
      origin: calendar && !i ? -1 : undefined,
      min: 0,
      max: 20,
      missing: 0,
      count: 500,
    })),
  };
  const query = vi
    .fn<
      (paths: [Trace["x"], Trace["y"]][], options: HoverQuery) => Promise<Hit[]>
    >()
    .mockResolvedValue([sample]);
  const view = {
    left: 30,
    top: 40,
    width: 200,
    height: 100,
    bounds: [0, 2, 0, 4] as Bounds,
    logX: false,
    logY: false,
  };
  const onMode = vi.fn();
  const mount = (unified: boolean) => {
    render(
      <Hover
        canvas={canvas}
        plot={plot}
        fit={fit}
        hidden={hidden}
        unified={unified}
        query={query}
        geometry={() => view}
        onMode={onMode}
      />,
      root,
    );
  };
  mount(false);
  const pointer = (type: string, x = 10, y = 20) => {
    canvas.dispatchEvent(
      new PointerEvent(type, { clientX: x + 30, clientY: y + 40, button: 0 }),
    );
  };
  return { canvas, mount, onMode, pointer, query, view };
}

function key(key: string, init: KeyboardEventInit = {}) {
  return window.dispatchEvent(
    new KeyboardEvent("keydown", { key, cancelable: true, ...init }),
  );
}

it("shows the original visible series and highlights the returned CSS position", async () => {
  const { query, pointer } = setup(["signal"]);
  expect(query).not.toHaveBeenCalled();
  await act(async () => {
    pointer("pointermove", 12, 21);
    await Promise.resolve();
  });
  expect(query).toHaveBeenCalledExactlyOnceWith([["root.time", "root.other"]], {
    width: 200,
    height: 100,
    bounds: [0, 2, 0, 4],
    logX: false,
    logY: false,
    unified: false,
    x: 12,
    y: 21,
  });
  const tip = root.querySelector('[role="tooltip"]');
  expect(tip?.textContent).toContain("other · Control");
  expect(tip?.textContent).toContain("point 238");
  expect(tip?.textContent).toContain("time · Time = 1.98401 ms");
  expect(tip?.textContent).toContain("5412 counts");
  const dot = root.querySelector<HTMLElement>(".plot-highlight");
  expect(dot?.style.left).toBe("40px");
  expect(dot?.style.top).toBe("60px");
  await act(async () => {
    pointer("pointermove", -1);
    await Promise.resolve();
  });
  expect(root.textContent).toBe("");
  expect(query).toHaveBeenCalledOnce();
});

it("copies full values, pins several readings and respects dialogs", async () => {
  const { canvas, query, pointer, onMode, mount } = setup();
  const copy = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
  await act(async () => {
    pointer("pointermove");
    await Promise.resolve();
  });
  expect(key("c", { metaKey: true })).toBe(false);
  expect(copy).toHaveBeenLastCalledWith("signal\t1.98401234\t5412\t238");
  expect(key("h")).toBe(false);
  expect(onMode).toHaveBeenCalledWith(true);
  query.mockResolvedValue([
    sample,
    { ...sample, series: 1, x: 2, y: 3, index: 20 },
  ]);
  await act(async () => {
    mount(true);
    await Promise.resolve();
  });
  expect(query.mock.lastCall?.[1].unified).toBe(true);
  expect(root.querySelectorAll(".plot-value")).toHaveLength(2);
  await act(async () => {
    pointer("click");
    pointer("click", 110);
    pointer("pointerleave");
    await Promise.resolve();
  });
  await act(async () => {
    canvas.dispatchEvent(new WheelEvent("wheel", { deltaY: 5 }));
    await Promise.resolve();
  });
  expect(root.querySelectorAll(".pinned")).toHaveLength(2);
  expect(key("c", { ctrlKey: true })).toBe(false);
  expect(copy).toHaveBeenLastCalledWith(
    "signal\t1.98401234\t5412\t238\nother\t2\t3\t20",
  );
  const dialog = document.createElement("dialog");
  document.body.append(dialog);
  dialog.showModal();
  try {
    expect(key("c", { ctrlKey: true })).toBe(true);
    expect(key("H")).toBe(true);
    key("Escape");
    expect(root.querySelectorAll(".pinned")).toHaveLength(2);
  } finally {
    dialog.close();
    dialog.remove();
  }
  await act(async () => {
    key("Escape");
    await Promise.resolve();
  });
  expect(root.textContent).toBe("");
});

it("uses calendar dates for hits and inverts logarithms for the cursor", async () => {
  const { query, pointer, view } = setup([], true);
  query.mockResolvedValueOnce([{ ...sample, x: -1 }]).mockResolvedValue([]);
  await act(async () => {
    pointer("pointermove");
    await Promise.resolve();
  });
  expect(root.textContent).toContain("1969-12-31T23:59:59");
  view.logY = true;
  await act(async () => {
    pointer("pointermove", 100, 50);
    await Promise.resolve();
  });
  expect(root.querySelector(".plot-cursor")?.textContent).toContain(
    "1970-01-01T00:00:00 · y = 100 counts",
  );
  expect(root.querySelector(".plot-highlight")).toBeNull();
});

it("coalesces moves and rejects replies for stale pointers, views and pins", async () => {
  const { query, pointer, view } = setup();
  function deferred() {
    let resolve: (hits: Hit[]) => void = () => {
      throw new Error("Missing promise");
    };
    const promise = new Promise<Hit[]>((done) => {
      resolve = done;
    });
    return { promise, resolve };
  }
  const first = deferred();
  const second = deferred();
  const third = deferred();
  query
    .mockReturnValueOnce(first.promise)
    .mockReturnValueOnce(second.promise)
    .mockReturnValueOnce(third.promise);
  for (const x of [10, 20, 30, 40]) pointer("pointermove", x);
  expect(query).toHaveBeenCalledOnce();
  await act(async () => {
    first.resolve([sample]);
    await first.promise;
  });
  expect(query).toHaveBeenCalledTimes(2);
  expect(query.mock.lastCall?.[1].x).toBe(40);
  expect(root.textContent).toBe("");
  view.bounds = [0, 1, 0, 1];
  await act(async () => {
    second.resolve([sample]);
    await second.promise;
  });
  expect(root.textContent).toBe("");
  pointer("click", 90);
  await act(async () => {
    key("Escape");
    third.resolve([sample]);
    await third.promise;
  });
  expect(root.textContent).toBe("");
  pointer("pointerdown", 10);
  pointer("click", 90);
  expect(query).toHaveBeenCalledTimes(3);
  render(null, root);
  pointer("pointermove");
  expect(query).toHaveBeenCalledTimes(3);
});

it("shows elapsed seconds together with the original timestamp", async () => {
  const { query, pointer } = setup([], true, true);
  query.mockResolvedValueOnce([{ ...sample, x: 1 }]);
  await act(async () => {
    pointer("pointermove");
    await Promise.resolve();
  });
  expect(root.textContent).toContain("2 s (1970-01-01T00:00:01)");
});

it("clears pins when the plot consumes a wheel gesture", async () => {
  const { canvas, pointer } = setup();
  await act(async () => {
    pointer("click");
    await Promise.resolve();
  });
  expect(root.querySelectorAll(".pinned")).toHaveLength(1);
  await act(async () => {
    const event = new WheelEvent("wheel", { deltaY: -40, cancelable: true });
    event.preventDefault();
    canvas.dispatchEvent(event);
    await Promise.resolve();
  });
  expect(root.querySelectorAll(".pinned")).toHaveLength(0);
});

function fitted(curve: FitResult["curve"]): FitResult {
  return {
    series: "signal",
    model: "gauss",
    curve,
    initial: [],
    parameters: [],
    derived: [],
    range: [0, 2],
    chisqRed: 1,
    iterations: 2,
    npts: 500,
    converged: true,
  };
}

it("reads and copies the sampled fit without inventing a row number", async () => {
  const { query, pointer } = setup(
    [],
    false,
    false,
    fitted([0, 1, 1, 2, 2, 3]),
  );
  const copy = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
  query.mockResolvedValue([{ ...sample, px: 107, py: 50 }]);
  await act(async () => {
    pointer("pointermove", 100, 50);
    await Promise.resolve();
  });
  expect(root.textContent).toContain("gauss");
  expect(root.textContent).toContain("Time = 1 ms");
  expect(root.textContent).toContain("y = 2 counts");
  expect(root.textContent).not.toContain("point");
  await act(async () => {
    pointer("click", 100, 50);
    pointer("pointerleave");
    await Promise.resolve();
  });
  expect(root.querySelector(".pinned")).toBeTruthy();
  expect(key("c", { ctrlKey: true })).toBe(false);
  expect(copy).toHaveBeenCalledWith("gauss\t1\t2");
});

it("prefers original data on ties and includes the visible fit in unified mode", async () => {
  const { query, pointer, mount } = setup(
    [],
    false,
    false,
    fitted([0, 1, 1, 2, 2, 3]),
  );
  const copy = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
  query.mockResolvedValue([{ ...sample, px: 100, py: 50, x: 1, y: 2 }]);
  await act(async () => {
    pointer("pointermove", 100, 50);
    await Promise.resolve();
  });
  expect(root.textContent).toContain("point 238");
  expect(root.textContent).not.toContain("gauss");
  await act(async () => {
    mount(true);
    pointer("pointermove", 100, 94);
    await Promise.resolve();
  });
  expect(root.querySelectorAll(".plot-value")).toHaveLength(2);
  expect(key("c", { metaKey: true })).toBe(false);
  expect(copy).toHaveBeenCalledWith("signal\t1\t2\t238\ngauss\t1\t2");
});

it("uses log coordinates, elapsed seconds and the original date-time origin for fit values", async () => {
  const { query, pointer, view } = setup(
    [],
    true,
    true,
    fitted([0, 2, 1, 3, 10, 100, 11, 200]),
  );
  view.logX = true;
  view.logY = true;
  query.mockResolvedValue([]);
  await act(async () => {
    pointer("pointermove", 100, 50);
    await Promise.resolve();
  });
  expect(root.textContent).toContain("10 s (1970-01-01T00:00:09)");
  expect(root.textContent).toContain("y = 100 counts");
  const copy = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
  const other = setup([], true, false, fitted([0, 1, 1.25, 2, 2, 3]));
  other.query.mockResolvedValue([]);
  await act(async () => {
    other.pointer("pointermove", 125, 50);
    await Promise.resolve();
  });
  expect(root.textContent).toContain("1970-01-01T00:00:00.25");
  expect(key("c", { ctrlKey: true })).toBe(false);
  expect(copy).toHaveBeenCalledWith("gauss\t1970-01-01T00:00:00.25\t2");
});

it("ignores hidden, preview, isolated and clipped fit samples", async () => {
  const line = fitted([0, 1, 1, 2, 2, 3]);
  for (const [hidden, fit] of [
    [["signal"], line],
    [[], { ...line, preview: true }],
    [[], fitted([0, null, 1, 2, 2, null])],
    [[], fitted([0, 1, 1, 4.02, 2, 1])],
  ] as const) {
    const { pointer, query } = setup([...hidden], false, false, fit);
    query.mockResolvedValue([]);
    for (const y of [50, 0]) {
      await act(async () => {
        pointer("pointermove", 100, y);
        await Promise.resolve();
      });
      expect(root.querySelector(".plot-value")).toBeNull();
    }
  }
});

it("uses an eight-pixel trigger and finds the nearest fit X for a unified data reading", async () => {
  const { pointer, query, mount } = setup(
    [],
    false,
    false,
    fitted([0, 1, 1, 2, 2, 3]),
  );
  query.mockResolvedValue([]);
  await act(async () => {
    pointer("pointermove", 109, 50);
    await Promise.resolve();
  });
  expect(root.querySelector(".plot-value")).toBeNull();
  await act(async () => {
    pointer("pointermove", 108, 50);
    await Promise.resolve();
  });
  expect(root.textContent).toContain("gauss");
  query.mockResolvedValue([{ ...sample, px: 114, py: 50, x: 1.14, y: 2 }]);
  await act(async () => {
    mount(true);
    pointer("pointermove", 114, 50);
    await Promise.resolve();
  });
  expect(root.querySelectorAll(".plot-value")).toHaveLength(2);
  expect(root.textContent).toContain("Time = 1 ms");
});
