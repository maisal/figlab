// @vitest-environment happy-dom
import { render } from "preact";
import { afterEach, expect, it, vi } from "vitest";
import { ColumnPanel } from "./columns";
import { initialSelection, type Column, type Selection } from "./selection";

function numeric(name: string): Column {
  return { name, type: "number", count: 1000, missing: 0, min: 0, max: 9 };
}

const date: Column = {
  ...numeric("date"),
  type: "datetime",
  min: "2026-03-01T00:00:00",
  max: "2026-03-02T00:00:00",
};
const text: Column = {
  ...numeric("group"),
  type: "string",
  min: null,
  max: null,
};
const missing: Column = {
  ...numeric("empty"),
  missing: 1000,
  min: null,
  max: null,
};
const series = ["a", "b", "c", "d", "e", "f", "g"].map(numeric);

it("keeps the first usable X and overlays up to six remaining numeric columns", () => {
  const x = numeric("x");
  expect(
    initialSelection([text, missing, x, date, ...series.slice(0, 6)]),
  ).toEqual({
    x: "x",
    y: ["a", "b", "c", "d", "e", "f"],
  });
  const constant = { ...numeric("flat"), min: 9 };
  expect(initialSelection([text, date, constant, ...series.slice(1)])).toEqual({
    x: "date",
    y: ["flat"],
  });
});

it("needs a distinct numeric Y with data", () => {
  expect(initialSelection([])).toBeNull();
  expect(initialSelection([text, date, missing])).toBeNull();
  expect(initialSelection([text, numeric("a"), missing])).toBeNull();
  expect(initialSelection([numeric("a"), date])).toEqual({
    x: "date",
    y: ["a"],
  });
});

const root = document.createElement("main");
afterEach(() => {
  render(null, root);
  root.remove();
});

function input(axis: "X" | "Y", name: string) {
  const type = axis === "X" ? "radio" : "checkbox";
  const node = root.querySelector<HTMLInputElement>(
    `input[type=${type}][value="${name}"]`,
  );
  if (!node) throw new Error("Missing control for " + name);
  return node;
}

function show(
  columns: Column[],
  selection = initialSelection(columns),
  disabled = false,
) {
  document.body.append(root);
  const onSelect = vi.fn<(next: Selection) => void>();
  render(
    <ColumnPanel
      columns={columns}
      selection={selection}
      summary="UTF-8 · Header row"
      onSelect={onSelect}
      disabled={disabled}
      colors={
        new Map([
          ["a", "#d62728"],
          ["b", "#1f77b4"],
        ])
      }
    />,
    root,
  );
  return onSelect;
}

it("shows file metadata, the source label, units, range, and counts", () => {
  const a = { ...numeric("a"), label: "Signal", unit: "mV", missing: 2 };
  show([date, a, text, missing]);
  expect(root.textContent).toContain("UTF-8 · Header row");
  const row = input("Y", "a").closest("tr");
  expect(row?.textContent).toContain("Signal (mV)");
  expect(row?.textContent).toContain("Min 0");
  expect(row?.textContent).toContain("Max 9");
  expect(row?.textContent).toContain("1,000 points");
  expect(row?.textContent).toContain("2 missing");
  expect(row?.querySelector(".column-swatch")).toBeTruthy();
  expect(input("Y", "a").getAttribute("aria-label")).toBe(
    "Y series Signal (a)",
  );
  expect(input("X", "date").checked).toBe(true);
  expect(input("Y", "a").checked).toBe(true);
  expect(input("X", "a").disabled).toBe(true);
  expect(input("Y", "date").disabled).toBe(true);
  for (const name of ["empty", "group"]) {
    expect(input("X", name).disabled).toBe(true);
    expect(input("Y", name).disabled).toBe(true);
  }
});

it("toggles Y in file order and keeps one series selected", () => {
  const columns = [numeric("x"), numeric("a"), numeric("b")];
  const remove = show(columns);
  expect(input("Y", "x").disabled).toBe(true);
  input("Y", "a").click();
  expect(remove).toHaveBeenCalledWith({ x: "x", y: ["b"] });
  const add = show(columns, { x: "x", y: ["b"] });
  expect(root.querySelectorAll(".column-swatch")).toHaveLength(1);
  expect(input("Y", "b").disabled).toBe(true);
  input("Y", "a").click();
  expect(add).toHaveBeenCalledWith({ x: "x", y: ["a", "b"] });
});

it("drops the new X from Y and swaps axes when it was the only Y", () => {
  const columns = [numeric("x"), numeric("a"), numeric("b")];
  const change = show(columns);
  input("X", "a").click();
  expect(change).toHaveBeenCalledWith({ x: "a", y: ["b"] });
  const swap = show(columns, { x: "a", y: ["b"] });
  input("X", "b").click();
  expect(swap).toHaveBeenCalledWith({ x: "b", y: ["a"] });
  const replace = show([date, ...columns], { x: "date", y: ["b"] });
  input("X", "b").click();
  expect(replace).toHaveBeenCalledWith({ x: "b", y: ["x"] });
});

it("restores the previous controls after a rejected selection and blocks changes while busy", () => {
  const columns = [numeric("x"), numeric("a"), numeric("b")];
  show(columns);
  input("X", "b").click();
  const busy = show(columns, initialSelection(columns), true);
  for (const control of root.querySelectorAll("input"))
    expect(control.disabled).toBe(true);
  input("Y", "a").click();
  expect(busy).not.toHaveBeenCalled();
  show(columns);
  expect(input("X", "x").checked).toBe(true);
  expect(input("X", "b").checked).toBe(false);
  expect(input("Y", "b").checked).toBe(true);
});

it("explains why there is no line to plot", () => {
  show([date, text]);
  expect(root.textContent).toContain("at least one numeric Y");
  expect(root.querySelector("input")).toBeNull();
});

it("keeps elapsed labels for Y changes and resets them on another X", () => {
  const columns = [date, numeric("a"), numeric("b")];
  const choose = show(columns);
  const mode = root.querySelector("select");
  if (!mode) throw new Error("Missing X-axis labels");
  expect(mode.value).toBe("calendar");
  mode.value = "elapsed";
  mode.dispatchEvent(new Event("change", { bubbles: true }));
  const selection = { x: "date", y: ["a", "b"], elapsed: true };
  expect(choose).toHaveBeenCalledWith(selection);
  const select = show(columns, selection);
  input("Y", "b").click();
  expect(select).toHaveBeenCalledWith({ ...selection, y: ["a"] });
  input("X", "b").click();
  expect(select).toHaveBeenLastCalledWith({ x: "b", y: ["a"] });
  show(columns, { x: "b", y: ["a"] });
  expect(root.querySelector("select")).toBeNull();
});
