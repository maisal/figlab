import { useSignal } from "@preact/signals";
import { useEffect, useMemo, useRef } from "preact/hooks";
import type { PlotBridge, TableCells, TableResult } from "./bridge";
import type { TableRange } from "./messages";
import {
  cellText,
  checkSize,
  maxColumns,
  maxRows,
  type TableArray,
} from "./table-data";
import { TableLayout } from "./table-layout";
import { statusMessage } from "./status";
import "./table.css";

const px = (value: number) => String(value) + "px";
const rowHeight = 32;
const headerHeight = 44;
const cellWidth = 232;
const indexWidth = 94;
// A browser cannot lay out a 320 million pixel track for 10 million rows.
// Compress the scroll distance only. The visible rows stay at full size.
const track = (size: number) => Math.min(size, 12_000_000);

function scale(size: number, view: number) {
  return size > view ? (size - view) / (track(size) - view) : 1;
}

export function windowAt(
  total: number,
  size: number,
  view: number,
  scroll: number,
) {
  const length = total * size;
  const position = Math.max(0, Math.min(scroll, track(length) - view));
  const logical = position * scale(length, view);
  const first = Math.floor(logical / size);
  const end = Math.min(total, Math.ceil((logical + view) / size));
  return {
    first,
    count: end - first,
    offset: position - (logical - first * size),
  };
}

type Window = TableRange & { x: number; y: number; source: TableLayout };
function same(a: TableRange, b: TableRange) {
  return (
    a.row === b.row &&
    a.rows === b.rows &&
    a.column === b.column &&
    a.columns === b.columns
  );
}

// Bound the text sent to layout and the tooltip. Do not split a surrogate pair.
function shorten(text: string) {
  if (text.length <= 1024) return text;
  const last = text.charCodeAt(1023);
  return text.slice(0, last >= 0xd800 && last <= 0xdbff ? 1023 : 1024) + "…";
}

type Point = { row: number; column: number };
type Picked = { from: Point; to: Point };

function rectangle({ from, to }: Picked): TableRange {
  return {
    row: Math.min(from.row, to.row),
    column: Math.min(from.column, to.column),
    rows: Math.abs(from.row - to.row) + 1,
    columns: Math.abs(from.column - to.column) + 1,
  };
}

type Page = { range: TableRange; cells: TableCells; source: TableLayout };
type TableSource = Pick<PlotBridge, "tableCells" | "editTable">;

function useWindow(session: TableSource, layout: TableLayout) {
  const viewport = useRef<HTMLDivElement>(null);
  const view = useSignal<Window | null>(null);
  const page = useSignal<Page | null>(null);
  const error = useSignal("");
  useEffect(() => {
    const node = viewport.current;
    if (!node) return;
    let active = true;
    let pending = false;
    let frame = 0;
    let latest: TableRange | undefined;
    async function load(range: TableRange) {
      pending = true;
      try {
        const keys = layout.keys(range.column, range.columns);
        const cells = keys.length
          ? await session.tableCells(keys, range.row, range.rows)
          : [];
        if (active && latest && same(latest, range))
          page.value = { range, cells, source: layout };
      } catch (reason) {
        if (active && latest && same(latest, range))
          error.value = statusMessage(reason);
      } finally {
        pending = false;
        // A fast scrollbar drag can skip many windows. Only fetch the last.
        if (active && latest && !same(latest, range)) void load(latest);
      }
    }
    const update = () => {
      const width = node.clientWidth - indexWidth;
      const height = node.clientHeight - headerHeight;
      if (width <= 0 || height <= 0) return;
      const vertical = windowAt(
        Math.max(1, layout.height),
        rowHeight,
        height,
        node.scrollTop,
      );
      const horizontal = windowAt(
        layout.width + 1,
        cellWidth,
        width,
        node.scrollLeft,
      );
      const range = {
        row: vertical.first,
        rows: Math.min(maxRows, vertical.count),
        column: horizontal.first,
        columns: Math.min(maxColumns, horizontal.count),
      };
      view.value = {
        ...range,
        x: horizontal.offset,
        y: vertical.offset,
        source: layout,
      };
      if (latest && same(latest, range)) return;
      latest = range;
      error.value = "";
      if (!pending) void load(range);
    };
    const schedule = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(update);
    };
    const observer = new ResizeObserver(schedule);
    observer.observe(node);
    node.addEventListener("scroll", schedule);
    update();
    return () => {
      active = false;
      observer.disconnect();
      cancelAnimationFrame(frame);
      node.removeEventListener("scroll", schedule);
    };
  }, [layout, session, error, view, page]);
  const range = view.value?.source === layout ? view.value : null;
  const data = page.value?.source === layout ? page.value : null;
  return { viewport, range, data, error };
}

type ViewProps = {
  session: TableSource;
  initial: TableArray[];
  onCommit: (result: TableResult) => void;
  onBusy: (pending: boolean) => void;
};

export function TableView({ session, initial, onCommit, onBusy }: ViewProps) {
  const arrays = useSignal(initial);
  const axes = useSignal(false);
  const catalog = arrays.value;
  const showAxes = axes.value;
  const layout = useMemo(
    () => new TableLayout(catalog, showAxes),
    [catalog, showAxes],
  );
  const { viewport, range, data, error } = useWindow(session, layout);
  const issue = useSignal("");
  const note = useSignal("");
  const selected = useSignal<number | null>(null);
  const pick = useSignal<Picked | null>(null);
  const draft = useSignal<string | null>(null);
  const editor = useRef<HTMLTextAreaElement>(null);
  const editing = draft.value !== null;
  useEffect(() => {
    if (editing) editor.current?.focus();
  }, [editing]);
  const name = useSignal("");
  const pending = useSignal(false);
  const ready = data && range && same(range, data.range);
  const visible = range
    ? Array.from({ length: range.columns }, (_, i) =>
        layout.field(range.column + i),
      )
    : [];
  const total = Math.max(1, layout.height);
  const length = total * rowHeight;
  const width = (layout.width + 1) * cellWidth;
  const focus = pick.value?.to;
  const area = pick.value && rectangle(pick.value);
  const field = focus && layout.field(focus.column);

  function move(next: Point, extend = false, ensure = false) {
    if (pending.value) return;
    const node = viewport.current;
    if (!node) return;
    issue.value = "";
    note.value = "";
    draft.value = null;
    pick.value = {
      from: extend && pick.value ? pick.value.from : next,
      to: next,
    };
    node.focus({ preventScroll: true });
    if (!ensure) return;
    const h = node.clientHeight - headerHeight,
      w = node.clientWidth - indexWidth;
    const scroll = (
      index: number,
      size: number,
      length: number,
      space: number,
      current: number,
    ) => {
      const step = scale(length, space);
      const position = index * size;
      if (position < current * step) return Math.floor(position / step);
      if (position + size > current * step + space)
        return Math.ceil((position + size - space) / step);
      return current;
    };
    node.scrollTop = scroll(next.row, rowHeight, length, h, node.scrollTop);
    node.scrollLeft = scroll(next.column, cellWidth, width, w, node.scrollLeft);
  }

  function edit() {
    if (
      !focus ||
      !field ||
      area?.rows !== 1 ||
      area.columns !== 1 ||
      field.readOnly ||
      pending.value ||
      focus.row >= field.count
    )
      return;
    const value =
      data?.cells[focus.column - data.range.column]?.[
        focus.row - data.range.row
      ];
    if (field.key && value === undefined) {
      issue.value = "Scroll to the selected cell before editing.";
      return;
    }
    issue.value = "";
    draft.value =
      value === undefined || value === null ? "" : cellText(value, field.type);
  }

  async function commit(text: string | null, literal: boolean) {
    if (!area || pending.value) return;
    try {
      if (text !== null) checkSize(text);
      pending.value = true;
      onBusy(true);
      const result = await session.editTable({
        row: area.row,
        columns: layout.keys(area.column, maxColumns),
        text,
        literal,
        name: name.value,
      });
      pick.value = null;
      draft.value = null;
      name.value = "";
      issue.value = "";
      note.value = "Applied to the project.";
      arrays.value = result.arrays;
      onCommit(result);
      viewport.current?.focus({ preventScroll: true });
    } catch (reason) {
      issue.value = statusMessage(reason);
    } finally {
      pending.value = false;
      onBusy(false);
    }
  }

  function copy(event: ClipboardEvent) {
    if (!area || !event.clipboardData || pending.value) return;
    event.preventDefault();
    try {
      const { row, rows, column, columns } = area;
      if (
        rows > maxRows ||
        columns > maxColumns ||
        column + columns > layout.width
      )
        throw new Error("Select up to 256 rows and 64 columns of data.");
      if (
        data &&
        row >= data.range.row &&
        row + rows <= data.range.row + data.range.rows &&
        column >= data.range.column &&
        column + columns <= data.range.column + data.range.columns
      ) {
        const x = column - data.range.column,
          y = row - data.range.row;
        const cells = data.cells
          .slice(x, x + columns)
          .map((values) => values.slice(y, y + rows));
        event.clipboardData.setData("text/plain", layout.copy(area, cells));
      } else {
        // Request just the selected rectangle when it crosses the viewport.
        if (
          !("ClipboardItem" in window) ||
          !("clipboard" in navigator) ||
          !("write" in navigator.clipboard)
        )
          throw new Error(
            "Select a smaller visible range to copy in this browser.",
          );
        const text = session
          .tableCells(layout.keys(column, columns), row, rows)
          .then(
            (cells) =>
              new Blob([layout.copy(area, cells)], { type: "text/plain" }),
          );
        // A browser may replace the worker error with a generic clipboard
        // failure. Preserve the original diagnostic even in that case.
        const failure = text.then(
          () => "Could not copy. Select a smaller visible range.",
          statusMessage,
        );
        void navigator.clipboard
          .write([new ClipboardItem({ "text/plain": text })])
          .catch(async () => {
            issue.value = await failure;
          });
      }
    } catch (reason) {
      issue.value = statusMessage(reason);
    }
  }

  return (
    <>
      <div class="table-tools">
        <span>
          {layout.height.toLocaleString("en-US")} rows · {layout.width} columns
        </span>
        {catalog.some((a) => a.coordinates || a.x) && (
          <label>
            <input
              type="checkbox"
              checked={axes.value}
              disabled={pending.value}
              onChange={() => {
                pick.value = null;
                draft.value = null;
                axes.value = !axes.value;
              }}
            />{" "}
            Coordinates
          </label>
        )}
        <button
          class="secondary"
          disabled={pending.value}
          onClick={() => {
            move({ column: layout.width, row: 0 }, false, true);
          }}
        >
          New column
        </button>
        <form
          onSubmit={(event) => {
            event.preventDefault();
            const node = viewport.current;
            if (!node) return;
            const index = Number(
              new FormData(event.currentTarget).get("index"),
            );
            const height = node.clientHeight - headerHeight;
            selected.value = index;
            node.scrollTop =
              (index * rowHeight - (height - rowHeight) / 2) /
              scale(length, height);
            move({ row: index, column: range?.column ?? 0 });
          }}
        >
          <label>
            Index{" "}
            <input
              type="number"
              name="index"
              min={0}
              max={total - 1}
              required
              placeholder="0"
            />
          </label>
          <button class="secondary" disabled={pending.value}>
            Go
          </button>
        </form>
      </div>
      <div
        ref={viewport}
        class="table-view"
        tabIndex={0}
        role="region"
        aria-label="Scroll data"
        onCopy={copy}
        onPaste={(event) => {
          if (
            !event.clipboardData ||
            !event.clipboardData.types.includes("text/plain")
          )
            return;
          event.preventDefault();
          if (area)
            void commit(event.clipboardData.getData("text/plain"), false);
          else issue.value = "Select the first destination cell.";
        }}
        onKeyDown={(event) => {
          if (event.ctrlKey || event.metaKey || event.altKey || pending.value)
            return;
          if (event.key === "Enter" || event.key === "F2") {
            event.preventDefault();
            edit();
            return;
          }
          const node = event.currentTarget;
          const height = node.clientHeight - headerHeight;
          if (event.key.startsWith("Arrow")) {
            event.preventDefault();
            const current = focus ?? {
              row: range?.row ?? 0,
              column: range?.column ?? 0,
            };
            const dx =
              event.key === "ArrowRight"
                ? 1
                : event.key === "ArrowLeft"
                  ? -1
                  : 0;
            const dy =
              event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
            move(
              {
                column: Math.min(
                  layout.width,
                  Math.max(0, current.column + dx),
                ),
                row: Math.min(total - 1, Math.max(0, current.row + dy)),
              },
              event.shiftKey,
              true,
            );
            return;
          }
          const step = scale(length, height);
          const distance = {
            PageUp: -height,
            PageDown: height,
            Home: -length,
            End: length,
          }[event.key];
          if (typeof distance === "number") {
            event.preventDefault();
            node.scrollTop +=
              Math.sign(distance) * Math.ceil(Math.abs(distance) / step);
          }
        }}
      >
        <div
          role="table"
          aria-label="Imported data"
          aria-rowcount={total + 1}
          aria-colcount={layout.width + 2}
          aria-busy={pending.value || (!ready && !error.value)}
          style={{
            height: px(track(length) + headerHeight),
            width: px(track(width) + indexWidth),
            "--index-width": px(indexWidth),
            "--cell-width": px(cellWidth),
            "--columns": String(layout.width + 1),
            "--row-height": px(rowHeight),
            "--head-height": px(headerHeight),
          }}
        >
          <div role="row" aria-rowindex={1} class="table-head">
            <div role="columnheader" aria-colindex={1}>
              Index
            </div>
            {range &&
              visible.map((column, i) => {
                const label = shorten(column.heading);
                return (
                  <div
                    key={range.column + i}
                    role="columnheader"
                    aria-colindex={range.column + i + 2}
                    title={label}
                    style={{ marginLeft: i === 0 ? px(range.x) : undefined }}
                  >
                    {label}
                  </div>
                );
              })}
          </div>
          {data &&
            range &&
            Array.from({ length: range.rows }, (_, i) => {
              const row = range.row + i;
              const offset = row - data.range.row;
              if (offset < 0 || offset >= data.range.rows) return null;
              return (
                <div
                  role="row"
                  key={row}
                  aria-rowindex={row + 2}
                  class={selected.value === row ? "table-mark" : undefined}
                  style={{ top: px(headerHeight + range.y + i * rowHeight) }}
                >
                  <div role="rowheader" aria-colindex={1}>
                    {row}
                  </div>
                  {visible.map((field, j) => {
                    const column = range.column + j;
                    const value =
                      data.cells[column - data.range.column]?.[offset];
                    const text =
                      value === null || value === undefined
                        ? ""
                        : shorten(cellText(value, field.type));
                    const chosen =
                      area &&
                      row >= area.row &&
                      row < area.row + area.rows &&
                      column >= area.column &&
                      column < area.column + area.columns;
                    return (
                      <div
                        key={column}
                        role="cell"
                        aria-colindex={column + 2}
                        title={value === null ? "Missing" : text}
                        class={
                          chosen
                            ? "table-selection"
                            : row >= field.count
                              ? "table-outside"
                              : ""
                        }
                        style={{
                          marginLeft: j === 0 ? px(range.x) : undefined,
                        }}
                        onClick={(e) => {
                          move({ row, column }, e.shiftKey);
                        }}
                        onDblClick={edit}
                      >
                        {value === null ? (
                          <span role="img" aria-label="Missing">
                            —
                          </span>
                        ) : !field.key && row === 0 ? (
                          "Paste here"
                        ) : (
                          text
                        )}
                      </div>
                    );
                  })}
                </div>
              );
            })}
        </div>
      </div>
      {field && area ? (
        <form
          class="table-edit"
          onSubmit={(e) => {
            e.preventDefault();
            if (draft.value !== null) void commit(draft.value, true);
            else viewport.current?.focus();
          }}
        >
          <span aria-live="polite">
            {area.rows > 1 || area.columns > 1
              ? String(area.rows) + " × " + String(area.columns) + " cells"
              : shorten(field.name) + " · " + String(focus.row)}
          </span>
          {!field.key && (
            <label>
              Name{" "}
              <input
                value={name.value}
                placeholder="Automatic"
                maxLength={255}
                onInput={(e) => {
                  name.value = e.currentTarget.value;
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !e.isComposing) {
                    e.preventDefault();
                    viewport.current?.focus();
                  }
                }}
                onPaste={(e) => {
                  const text = e.clipboardData?.getData("text/plain");
                  if (text && /[\t\r\n]/.test(text)) {
                    e.preventDefault();
                    void commit(text, false);
                  }
                }}
              />
            </label>
          )}
          {area.rows === 1 &&
            area.columns === 1 &&
            !field.readOnly &&
            focus.row < field.count &&
            (draft.value === null ? (
              <button
                type="button"
                class="secondary"
                disabled={pending.value}
                onClick={edit}
              >
                Edit cell
              </button>
            ) : (
              <>
                <textarea
                  aria-label="Cell value"
                  rows={1}
                  value={draft.value}
                  disabled={pending.value}
                  ref={editor}
                  onInput={(e) => {
                    draft.value = e.currentTarget.value;
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
                      e.preventDefault();
                      void commit(draft.value, true);
                    } else if (e.key === "Escape") {
                      e.preventDefault();
                      draft.value = null;
                      viewport.current?.focus();
                    }
                  }}
                />
                <button disabled={pending.value}>Apply</button>
                {field.key && (
                  <button
                    disabled={pending.value}
                    type="button"
                    class="secondary"
                    onClick={() => void commit(null, true)}
                  >
                    Missing
                  </button>
                )}
                <button
                  type="button"
                  class="secondary"
                  disabled={pending.value}
                  onClick={() => {
                    draft.value = null;
                    issue.value = "";
                    viewport.current?.focus();
                  }}
                >
                  Cancel
                </button>
              </>
            ))}
          {field.readOnly && <span>Read only</span>}
        </form>
      ) : (
        <div class="table-edit" aria-hidden="true" />
      )}
      <p class="table-note">
        {error.value || issue.value ? (
          <span role="alert" class="error">
            {issue.value || error.value}
          </span>
        ) : pending.value ? (
          "Applying changes…"
        ) : (
          note.value ||
          "Select a cell to paste or edit. Shift-click extends the selection. Copy as TSV. A dash marks a missing value."
        )}
      </p>
    </>
  );
}

export function TableButton({
  file,
  openSession,
  disabled,
  onClose,
  onCommit,
}: {
  file: string;
  openSession: () => Promise<PlotBridge>;
  disabled: boolean;
  onClose: () => void;
  onCommit: (result: TableResult) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const session = useSignal<{
    session: PlotBridge;
    initial: TableArray[];
  } | null>(null);
  const loading = useSignal("");
  const busy = useSignal(false);
  const serial = useRef(0);
  async function open() {
    dialog.current?.showModal();
    const ticket = ++serial.current;
    loading.value = "Reading arrays…";
    try {
      const bridge = await openSession();
      const initial = await bridge.tableArrays();
      if (ticket === serial.current)
        session.value = { session: bridge, initial };
    } catch (reason) {
      if (ticket === serial.current) loading.value = statusMessage(reason);
    }
  }
  return (
    <>
      <button
        class="secondary"
        aria-haspopup="dialog"
        disabled={disabled}
        onClick={() => void open()}
      >
        Table
      </button>
      <dialog
        ref={dialog}
        class="data-table"
        aria-labelledby="table-file"
        onCancel={(event) => {
          if (busy.value) event.preventDefault();
        }}
        onClose={() => {
          serial.current++;
          session.value = null;
          onClose();
        }}
      >
        <div class="table-title">
          <h2 id="table-file">{file}</h2>
          <form method="dialog">
            <button class="secondary" disabled={busy.value}>
              Close
            </button>
          </form>
        </div>
        {session.value ? (
          <TableView
            {...session.value}
            onCommit={onCommit}
            onBusy={(flag) => {
              busy.value = flag;
            }}
          />
        ) : (
          <p role="status">{loading.value}</p>
        )}
      </dialog>
    </>
  );
}
