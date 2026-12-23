// @vitest-environment happy-dom
import { render } from "preact";
import { act } from "preact/test-utils";
import { afterEach, expect, it, vi } from "vitest";
import type { Column } from "./selection";
import type { TableCells } from "./bridge";
import type { TableKey } from "./table-data";
import { TableView, windowAt } from "./table";

it("requests only visible rows including partially visible edges", () => {
  expect(windowAt(10, 32, 96, 0)).toEqual({ first: 0, count: 3, offset: 0 });
  expect(windowAt(10, 32, 96, 33)).toEqual({ first: 1, count: 4, offset: 32 });
  expect(windowAt(2, 32, 96, -10)).toEqual({ first: 0, count: 2, offset: 0 });
});

it("covers the start, middle and end of ten million rows on a bounded track", () => {
  const start = windowAt(10_000_000, 32, 400, 0);
  const middle = windowAt(10_000_000, 32, 400, (12_000_000 - 400) / 2);
  const end = windowAt(10_000_000, 32, 400, 12_000_000);
  expect(start.first).toBe(0);
  expect(middle.first).toBe(4_999_993);
  expect(middle.first + middle.count).toBe(5_000_007);
  expect(end.first + end.count).toBe(10_000_000);
  for (const w of [start, middle, end]) {
    expect(w.count).toBeLessThanOrEqual(14);
    expect(w.offset).toBeLessThan(12_000_000);
  }
});

const columns: Column[] = ["time", "signal", "note"].map((name) => ({
  name,
  type: "number",
  count: 10_000_000,
  missing: 0,
  min: 0,
  max: 100,
}));
const root = document.createElement("main");
afterEach(() => {
  render(null, root);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});
it("limits rapid scrolling to one outstanding request and discards stale replies", async () => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(140);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(558);
  let frame: FrameRequestCallback | undefined;
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    frame = callback;
    return 1;
  });
  function deferred() {
    let resolve: (value: TableCells) => void = () => {
      throw new Error("No promise");
    };
    const promise = new Promise<TableCells>((done) => {
      resolve = done;
    });
    return { promise, resolve };
  }
  const first = deferred();
  const next = deferred();
  const cells = vi
    .fn<(keys: TableKey[], row: number, rows: number) => Promise<TableCells>>()
    .mockReturnValueOnce(first.promise)
    .mockReturnValueOnce(next.promise);
  await act(() => {
    render(
      <TableView
        initial={columns.map((c) => ({ ...c, path: "root." + c.name }))}
        session={{ tableCells: cells, editTable: vi.fn() }}
        onCommit={vi.fn()}
        onBusy={vi.fn()}
      />,
      root,
    );
  });
  const keys = [{ path: "root.time" }, { path: "root.signal" }];
  expect(cells).toHaveBeenCalledExactlyOnceWith(keys, 0, 3);
  const node = root.querySelector<HTMLElement>("[role=region]");
  if (!node) throw new Error("No table viewport");
  for (const top of [5_000_000, 6_000_000, 11_999_904]) {
    await act(() => {
      node.scrollTop = top;
      node.dispatchEvent(new Event("scroll"));
      frame?.(1);
    });
  }
  expect(cells).toHaveBeenCalledTimes(1);
  await act(async () => {
    first.resolve([["old"]]);
    await first.promise;
  });
  expect(root.textContent).not.toContain("old");
  expect(cells).toHaveBeenCalledTimes(2);
  expect(cells).toHaveBeenLastCalledWith(keys, 9_999_997, 3);
  await act(async () => {
    next.resolve([
      ["a".repeat(1023) + "😀".repeat(100_000), 2, 3],
      [-0, 1.2345678901234567, null],
    ]);
    await next.promise;
  });
  expect(root.querySelectorAll("[role=rowheader]")).toHaveLength(3);
  expect(root.textContent).toContain("9999999");
  expect(root.textContent).toContain("1.2345678901234567");
  expect(root.textContent).toContain("-0");
  expect(root.querySelector('[role="img"][aria-label="Missing"]')).toBeTruthy();
  const firstCell = root.querySelector<HTMLElement>('[role="cell"]');
  expect(firstCell?.textContent).toBe("a".repeat(1023) + "…");
  expect(firstCell?.title).toBe(firstCell?.textContent);
});

it("retains the worker size error when the clipboard rejects an offscreen selection", async () => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(76);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(326);
  vi.stubGlobal(
    "ClipboardItem",
    class {
      constructor(readonly value: Record<string, Promise<Blob>>) {}
    },
  );
  const write = vi.fn().mockRejectedValue(new Error("Clipboard error"));
  vi.stubGlobal("navigator", { clipboard: { write } });
  const cells = vi
    .fn()
    .mockResolvedValueOnce([["a"]])
    .mockRejectedValue(
      new Error("E5007: visible text exceeds the 8 MiB table limit"),
    );
  await act(async () => {
    render(
      <TableView
        initial={[{ path: "root.tag", count: 4, type: "string" }]}
        session={{ tableCells: cells, editTable: vi.fn() }}
        onBusy={vi.fn()}
        onCommit={vi.fn()}
      />,
      root,
    );
    await Promise.resolve();
  });
  const node = root.querySelector<HTMLElement>("[role=region]");
  if (!node) throw new Error("No viewport");
  await act(() => {
    node.querySelector<HTMLElement>("[role=cell]")?.click();
  });
  await act(() => {
    node.dispatchEvent(
      new KeyboardEvent("keydown", { key: "ArrowDown", shiftKey: true }),
    );
  });
  await act(async () => {
    node.dispatchEvent(
      new ClipboardEvent("copy", {
        clipboardData: new DataTransfer(),
        cancelable: true,
      }),
    );
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
  expect(write).toHaveBeenCalledOnce();
  expect(root.querySelector("[role=alert]")?.textContent).toMatch(
    /E5007.*8 MiB/,
  );
});
