import { useSignal } from "@preact/signals";
import { useEffect, useRef } from "preact/hooks";
import type { PlotBridge, TableCells } from "./bridge";
import type { TableRange } from "./messages";
import { columnHeading, type Column } from "./selection";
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

type Window = TableRange & { x: number; y: number };
type Page = { range: TableRange; cells: TableCells; source: Column[] };
type Source = { session: Pick<PlotBridge, "cells">; columns: Column[] };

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

function display(value: string | number, column: Column) {
  if (
    column.type === "datetime" &&
    typeof value === "number" &&
    Number.isFinite(new Date(value * 1000).getTime())
  )
    return new Date(value * 1000).toISOString().slice(0, 19);
  if (typeof value === "string") return shorten(value);
  return Object.is(value, -0) ? "-0" : String(value);
}

export function TableView({ session, columns }: Source) {
  const viewport = useRef<HTMLDivElement>(null);
  const total = columns[0]?.count ?? 0;
  const view = useSignal<Window | null>(null);
  const page = useSignal<Page | null>(null);
  const error = useSignal("");
  const selected = useSignal<number | null>(null);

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
        const cells = await session.cells(range);
        if (active && latest && same(latest, range))
          page.value = { range, cells, source: columns };
      } catch (reason) {
        if (active && latest && same(latest, range))
          error.value =
            reason instanceof Error ? reason.message : "Could not load rows.";
      } finally {
        pending = false;
        // A fast scrollbar drag can skip many windows. Only fetch the last.
        if (active && latest && !same(latest, range)) void load(latest);
      }
    }
    const update = () => {
      const width = node.clientWidth - indexWidth;
      const height = node.clientHeight - headerHeight;
      if (width <= 0 || height <= 0 || !total) return;
      const vertical = windowAt(total, rowHeight, height, node.scrollTop);
      const horizontal = windowAt(
        columns.length,
        cellWidth,
        width,
        node.scrollLeft,
      );
      const range = {
        row: vertical.first,
        rows: vertical.count,
        column: horizontal.first,
        columns: horizontal.count,
      };
      view.value = { ...range, x: horizontal.offset, y: vertical.offset };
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
  }, [columns, session, total, error, view, page]);

  const range = view.value;
  const data = page.value?.source === columns ? page.value : null;
  const ready = data && range && same(range, data.range);
  const visible = range
    ? columns.slice(range.column, range.column + range.columns)
    : [];
  const length = total * rowHeight;
  return (
    <>
      <div class="table-tools">
        <span>
          {total.toLocaleString("en-US")} rows · {columns.length} columns
        </span>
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
            node.focus();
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
          <button class="secondary">Go</button>
        </form>
      </div>
      <div
        ref={viewport}
        class="table-view"
        tabIndex={0}
        role="region"
        aria-label="Scroll data"
        onKeyDown={(event) => {
          const node = event.currentTarget;
          const height = node.clientHeight - headerHeight;
          const step = scale(length, height);
          const move = {
            ArrowUp: -rowHeight,
            ArrowDown: rowHeight,
            PageUp: -height,
            PageDown: height,
            Home: -length,
            End: length,
          }[event.key];
          if (typeof move === "number") {
            event.preventDefault();
            node.scrollTop +=
              Math.sign(move) * Math.ceil(Math.abs(move) / step);
          }
        }}
      >
        <div
          role="table"
          aria-label="Imported data"
          aria-rowcount={total + 1}
          aria-colcount={columns.length + 1}
          aria-busy={!ready && !error.value}
          style={{
            height: px(track(length) + headerHeight),
            width: px(track(columns.length * cellWidth) + indexWidth),
            "--index-width": px(indexWidth),
            "--cell-width": px(cellWidth),
            "--columns": String(columns.length),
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
                const label = shorten(
                  columnHeading(column) +
                    (column.unit ? " (" + column.unit + ")" : ""),
                );
                return (
                  <div
                    key={column.name}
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
                  {visible.map((column, j) => {
                    const value =
                      data.cells[range.column + j - data.range.column]?.[
                        offset
                      ];
                    const text =
                      value === null || value === undefined
                        ? ""
                        : display(value, column);
                    return (
                      <div
                        key={column.name}
                        role="cell"
                        aria-colindex={range.column + j + 2}
                        title={value === null ? "Missing" : text}
                        style={{
                          marginLeft: j === 0 ? px(range.x) : undefined,
                        }}
                      >
                        {value === null ? (
                          <span role="img" aria-label="Missing">
                            —
                          </span>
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
      <p class="table-note">
        {error.value ? (
          <span role="alert" class="error">
            {error.value}
          </span>
        ) : (
          "Indices start at 0. A dash marks a missing value."
        )}
      </p>
    </>
  );
}

export function TableButton({
  file,
  session,
  columns,
  disabled,
}: Source & { file: string; disabled: boolean }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const open = useSignal(false);
  return (
    <>
      <button
        class="secondary"
        aria-haspopup="dialog"
        disabled={disabled}
        onClick={() => {
          dialog.current?.showModal();
          open.value = true;
        }}
      >
        Table
      </button>
      <dialog
        ref={dialog}
        class="data-table"
        aria-labelledby="table-file"
        onClose={() => {
          open.value = false;
        }}
      >
        <div class="table-title">
          <h2 id="table-file">{file}</h2>
          <form method="dialog">
            <button class="secondary">Close</button>
          </form>
        </div>
        {open.value && <TableView session={session} columns={columns} />}
      </dialog>
    </>
  );
}
