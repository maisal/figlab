// @vitest-environment happy-dom
import { render, type ComponentProps } from "preact";
import { act } from "preact/test-utils";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FitPanel } from "./fit-panel";
import { entries } from "../../spec/commands.json";
import {
  fitDigits,
  fitText,
  fitUnit,
  type FitRequest,
  type FitResult,
} from "./fit";

const root = document.createElement("main");
type Props = ComponentProps<typeof FitPanel>;

const fit: FitResult = {
  model: "gauss",
  range: [1.2, 2.8],
  parameters: [
    { name: "y0", value: 102.3245, error: 1.822, unit: "y" },
    { name: "a", value: 5310.234, error: 40.1, unit: "y" },
    { name: "x0", value: 1.984203, error: 0.00111, unit: "x" },
    { name: "w", value: 0.15031, error: 0.0016, unit: "x" },
  ],
  derived: [{ name: "area", value: 1414, error: 18, unit: "x*y" }],
  initial: [100, 5300, 2, 0.15],
  chisqRed: 1.08,
  npts: 412,
  iterations: 12,
  converged: true,
  curve: [1, 2, 3, null],
};

beforeEach(() => {
  vi.useFakeTimers();
  document.body.append(root);
});
afterEach(() => {
  render(null, root);
  root.remove();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

function deferred() {
  let resolve: (result: FitResult) => void = () => {};
  let reject: (error: Error) => void = () => {};
  const promise = new Promise<FitResult>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { resolve, reject, promise };
}

function setup() {
  const request = vi
    .fn<(opts: FitRequest, signal: AbortSignal) => Promise<FitResult>>()
    .mockResolvedValue(fit);
  const onResult = vi.fn();
  const onClear = vi.fn();
  const props: Props = {
    x: "x",
    series: ["signal", "control"],
    columns: ["x", "signal", "control", "sd"].map((name) => ({
      name,
      type: "number",
      min: 0,
      max: 10,
      count: 1000,
      missing: 0,
      unit: name === "x" ? "meV" : "counts",
    })),
    range: fit.range,
    selected: false,
    disabled: false,
    request,
    onResult,
    onClear,
  };
  const mount = (overrides: Partial<Props> = {}) => {
    render(<FitPanel {...props} {...overrides} />, root);
  };
  mount();
  return { mount, props, request, onClear, onResult };
}

function select(label: string) {
  const control = root.querySelector<HTMLSelectElement>(
    'select[aria-label="Fit ' + label + '"]',
  );
  if (!control) throw new Error("No select for " + label);
  return control;
}
async function choose(label: string, value: string) {
  const control = select(label);
  await act(async () => {
    control.value = value;
    control.dispatchEvent(new Event("change", { bubbles: true }));
    await Promise.resolve();
  });
}
async function flush() {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(60);
  });
}
function button(text: string) {
  const control = [...root.querySelectorAll("button")].find(
    (b) => b.textContent === text,
  );
  if (!control) throw new Error("No button for " + text);
  return control;
}
async function click(text: string) {
  await act(async () => {
    button(text).click();
    await Promise.resolve();
  });
}
async function input(name: string, value: string) {
  const node = root.querySelector<HTMLInputElement>(
    'input[aria-label="Initial ' + name + '"]',
  );
  if (!node) throw new Error("No field for " + name);
  await act(async () => {
    node.value = value;
    node.dispatchEvent(new Event("input", { bubbles: true }));
    await Promise.resolve();
  });
}

it("rounds to the second error digit across decimal places and decades", () => {
  expect(fitDigits(1.984203, 0.00111)).toEqual(["1.9842", "0.0011"]);
  expect(fitDigits(0.1538, 0.009999)).toEqual(["0.154", "0.010"]);
  expect(fitDigits(-345, 123)).toEqual(["-350", "120"]);
  expect(fitDigits(8.3253e-23, 2.716e-25)).toEqual(["8.325e-23", "2.7e-25"]);
  expect(fitDigits(0, 9.999e-14)).toEqual(["0", "1.0e-13"]);
  expect(fitDigits(0, 0)).toEqual(["0", "0"]);
  expect(fitDigits(42, null)).toEqual(["42", "—"]);
});

it("derives composite units only for known inputs and keeps units in one text cell", () => {
  expect(fitUnit("y/x^3", "s", "mV")).toBe("mV/s^3");
  expect(fitUnit("1/x", "s", "")).toBe("1/s");
  expect(fitUnit("x*y", "", "mV")).toBe("");
  expect(fitUnit("1", "s", "mV")).toBe("");
  expect(
    fitText([{ name: "a", value: -1, error: null, unit: "y" }], "", "=A1\tB\n"),
  ).toBe("name\tvalue\terror\tunit\na\t-1\t\t'=A1 B ");
});

it("opts in on the first visible series, shows errors and copies full precision TSV", async () => {
  const { request, onResult } = setup();
  await flush();
  expect(request).not.toHaveBeenCalled();
  expect(select("model").value).toBe("");
  expect(select("model").options).toHaveLength(19);
  expect(select("series").value).toBe("signal");
  await choose("model", "gauss");
  await flush();
  expect(request).toHaveBeenCalledExactlyOnceWith(
    {
      x: "x",
      y: "signal",
      model: "gauss",
      range: fit.range,
    },
    expect.any(AbortSignal),
  );
  expect(onResult).toHaveBeenCalledWith({ ...fit, series: "signal" });
  expect(root.textContent).toContain("412 points");
  expect(root.textContent).toContain("Converged · 12 iterations");
  expect(root.textContent).toContain("1.9842 ± 0.0011");
  expect(root.textContent).toContain("counts·meV");
  const copy = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
  await click("Copy");
  expect(copy).toHaveBeenCalledWith(
    "name\tvalue\terror\tunit\ny0\t102.3245\t1.822\tcounts\na\t5310.234\t40.1\tcounts\nx0\t1.984203\t0.00111\tmeV\nw\t0.15031\t0.0016\tmeV\narea\t1414\t18\tcounts·meV",
  );
  copy.mockRejectedValue(new Error());
  await click("Copy");
  expect(root.textContent).toContain("Could not copy");
  await choose("model", "");
  expect(select("model").options[1]?.value).toBe("gauss");
  expect(root.querySelector("table")).toBeNull();
  expect(onResult).toHaveBeenLastCalledWith(null);
});

it("changes weights and series, excludes hidden choices and reports elapsed seconds", async () => {
  const { mount, props, request, onResult, onClear } = setup();
  const columns = props.columns.map((c) =>
    c.name === "x" ? { ...c, type: "datetime" as const } : c,
  );
  mount({ columns, selected: true });
  await choose("model", "gauss");
  await choose("weights", "sd");
  await flush();
  expect(request.mock.lastCall?.[0].sigma).toBe("sd");
  expect(root.textContent).toContain("Selected time · 1.2 … 2.8 s");
  expect(root.textContent).toContain("counts·s");
  await click("Use visible range");
  expect(onClear).toHaveBeenCalledOnce();
  await choose("series", "control");
  await flush();
  expect(request.mock.lastCall?.[0].y).toBe("control");
  expect(request.mock.lastCall?.[0].sigma).toBeUndefined();
  mount({ series: ["signal"] });
  await flush();
  expect(request.mock.lastCall?.[0].y).toBe("signal");
  mount({ series: [] });
  await flush();
  expect(root.textContent).toContain("Show a series");
  expect(onResult).toHaveBeenLastCalledWith(null);
  expect(request).toHaveBeenCalledTimes(3);
});

it("coalesces a moving range and drops old results and errors", async () => {
  const { mount, request, onResult } = setup();
  const first = deferred();
  const second = deferred();
  request
    .mockReturnValueOnce(first.promise)
    .mockReturnValueOnce(second.promise);
  await choose("model", "line");
  await flush();
  await choose("model", "gauss");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1);
  });
  expect(request).toHaveBeenCalledTimes(2);
  expect(request.mock.calls[0]?.[1].aborted).toBe(true);
  expect(request.mock.calls[1]?.[1].aborted).toBe(false);
  for (let i = 0; i < 10; i++) mount({ range: [i, i + 1], selected: true });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(49);
  });
  expect(request).toHaveBeenCalledTimes(2);
  await flush();
  expect(request).toHaveBeenCalledTimes(3);
  expect(request.mock.lastCall?.[0].range).toEqual([9, 10]);
  await act(async () => {
    second.reject(new Error("Old error"));
    first.resolve({ ...fit, npts: 987 });
    await Promise.resolve();
  });
  expect(root.textContent).not.toContain("Old error");
  expect(root.textContent).toContain("412 points");
  expect(onResult).toHaveBeenLastCalledWith({ ...fit, series: "signal" });
  mount({ range: null });
  expect(onResult).toHaveBeenLastCalledWith(null);
  expect(root.querySelector("table")).toBeNull();
});

it("starts immediately when the same model is selected again after Off", async () => {
  const { request } = setup();
  await choose("model", "gauss");
  await flush();
  await choose("model", "");
  await choose("model", "gauss");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1);
  });
  expect(request).toHaveBeenCalledTimes(2);
});

it("keeps edited starts across range changes and refreshes on cancel", async () => {
  const { mount, request } = setup();
  await choose("model", "gauss");
  await flush();
  await click("Edit initial values");
  await input("w", "0.41");
  mount({ range: [1, 2] });
  await flush();
  expect(request).toHaveBeenCalledTimes(1);
  expect(
    root.querySelector<HTMLInputElement>('[aria-label="Initial w"]')?.value,
  ).toBe("0.41");
  await click("Cancel");
  await flush();
  expect(request.mock.lastCall?.[0].range).toEqual([1, 2]);
  expect(request.mock.lastCall?.[0].initial).toBeUndefined();
});

it.each(["Preview", "Retry"])(
  "refits when Cancel follows a moved range and %s",
  async (action) => {
    const { mount, request } = setup();
    await choose("model", "gauss");
    await flush();
    await click("Edit initial values");
    mount({ range: [1, 2] });
    if (action === "Retry")
      request.mockRejectedValueOnce(new Error("Invalid start"));
    else request.mockResolvedValueOnce({ ...fit, preview: true });
    await click(action);
    await flush();
    await click("Cancel");
    await flush();
    expect(request).toHaveBeenCalledTimes(3);
    expect(request.mock.lastCall?.[0].range).toEqual([1, 2]);
    expect(request.mock.lastCall?.[0].initial).toBeUndefined();
    expect(root.textContent).toContain("412 points");
  },
);

it("does not repeat a manual retry after an export", async () => {
  const { mount, request } = setup();
  await choose("model", "gauss");
  await flush();
  await click("Edit initial values");
  await input("w", "0.41");
  const range: [number, number] = [1, 2];
  mount({ range });
  await click("Retry");
  await flush();
  expect(request.mock.lastCall?.[0].initial?.at(-1)).toBe(0.41);
  mount({ range, disabled: true });
  mount({ range });
  await flush();
  expect(request).toHaveBeenCalledTimes(2);
});

it("warns on nonconvergence, previews edited values and retries", async () => {
  const { request, onResult } = setup();
  request.mockResolvedValueOnce({ ...fit, converged: false, chisqRed: null });
  await choose("model", "gauss");
  await flush();
  expect(root.textContent).toContain("Did not converge");
  await click("Edit initial values");
  await input("x0", "");
  expect(button("Retry").disabled).toBe(true);
  await input("x0", "1.93");
  const initial = [100, 5300, 1.93, 0.15];
  request.mockResolvedValueOnce({ ...fit, initial, preview: true });
  await click("Preview");
  expect(request.mock.lastCall?.[0]).toMatchObject({ initial, preview: true });
  expect(onResult).toHaveBeenLastCalledWith(
    expect.objectContaining({ preview: true }),
  );
  await click("Retry");
  expect(request.mock.lastCall?.[0]).toMatchObject({ initial });
  expect(request.mock.lastCall?.[0].preview).toBeUndefined();
  expect(root.textContent).toContain("Converged");
});

it("allows manual starts after failure and rejects a late preview on cancel", async () => {
  const { request, onResult } = setup();
  request.mockRejectedValueOnce(new Error("Invalid range"));
  await choose("model", "line");
  await flush();
  expect(root.querySelector('[role="alert"]')?.textContent).toBe(
    "Invalid range",
  );
  await click("Edit initial values");
  expect(button("Retry").disabled).toBe(true);
  await input("a", "0.5");
  await input("b", "1.1");
  const preview = deferred();
  request.mockReturnValueOnce(preview.promise);
  await click("Preview");
  await click("Cancel");
  await act(async () => {
    preview.resolve({ ...fit, preview: true });
    await Promise.resolve();
  });
  expect(request).toHaveBeenCalledTimes(2);
  expect(root.querySelector('[role="alert"]')?.textContent).toBe(
    "Invalid range",
  );
  expect(onResult).not.toHaveBeenCalledWith(
    expect.objectContaining({ preview: true }),
  );
});

it("distinguishes fit series with the same source label", () => {
  const { mount, props } = setup();
  const columns = props.columns.map((c) =>
    c.name === "control" ? { ...c, label: "signal" } : c,
  );
  mount({ columns });
  const options = select("series").options;
  expect(options[0]?.textContent).toBe("signal");
  expect(options[1]?.textContent).toBe("control · signal");
  expect(options[1]?.value).toBe("control");
});

it("keeps weights with their own series and blocks starts while disabled", async () => {
  const { mount, request } = setup();
  await choose("model", "gauss");
  await choose("weights", "sd");
  mount({ disabled: true });
  await flush();
  expect(root.querySelector("fieldset")?.disabled).toBe(true);
  expect(request).not.toHaveBeenCalled();
  mount();
  await flush();
  expect(request.mock.lastCall?.[0].sigma).toBe("sd");
  mount({ disabled: true });
  mount();
  await flush();
  expect(request).toHaveBeenCalledOnce();
  mount({ series: ["control"] });
  await flush();
  expect(request.mock.lastCall?.[0]).toMatchObject({ y: "control" });
  expect(request.mock.lastCall?.[0].sigma).toBeUndefined();
});

it("shows the selected model's catalog help and typesets the formula", async () => {
  setup();
  for (const item of entries.filter((entry) => entry.kind === "model")) {
    await choose("model", item.name);
    const details = root.querySelector("details");
    expect(details?.textContent).toContain(item.doc);
    expect(details?.textContent).toContain(item.body);
    expect(details?.textContent).toContain(item.guess);
    expect(details?.querySelector(".formula")).toBeTruthy();
    for (const q of [...(item.params ?? []), ...(item.derived ?? [])]) {
      expect(details?.textContent).toContain(q.doc);
      if (q.unit) expect(details?.textContent).toContain("unit " + q.unit);
      if ("expr" in q) expect(details?.textContent).toContain(q.expr);
      if ("constraint" in q && q.constraint)
        expect(details?.textContent).toContain(q.constraint);
    }
    for (const example of item.examples ?? [])
      expect(details?.textContent).toContain(example);
    if (item.name === "gauss") {
      expect(details?.querySelector("sub")?.textContent).toBe("0");
      expect(details?.querySelector("sup")?.textContent).toBe("2");
    }
  }
});
