import { useRef } from "preact/hooks";
import type { Trace } from "./graph";
import "./legend.css";

type Props = {
  traces: readonly Trace[];
  hidden: readonly string[];
  onChange: (next: string[]) => void;
};

export function Legend({ traces, hidden, onChange }: Props) {
  const firstClick = useRef<{ id: string; alone: boolean } | null>(null);
  const ids = traces.map((trace) => trace.id);
  const off = new Set(hidden);
  const visible = ids.filter((id) => !off.has(id));

  function isolate(id: string, restore: boolean) {
    firstClick.current = null;
    onChange(restore ? [] : ids.filter((name) => name !== id));
  }

  return (
    <div role="group" aria-label="Legend" class="plot-legend">
      {traces.map(({ id, style }) => {
        const alone = visible.length === 1 && visible[0] === id;
        return (
          <button
            key={id}
            type="button"
            aria-pressed={!off.has(id)}
            aria-keyshortcuts="Shift+Enter"
            title={
              id +
              " — Click to toggle. Double-click or press Shift+Enter to show only this series or restore all."
            }
            onClick={(event) => {
              // A double-click sends two clicks first. Toggle immediately,
              // then use the state before the first click to decide on restore.
              if (
                event.detail > 0 &&
                event.detail % 2 === 0 &&
                firstClick.current?.id === id
              )
                return;
              firstClick.current = { id, alone };
              onChange(
                ids.filter((name) =>
                  name === id ? !off.has(name) : off.has(name),
                ),
              );
            }}
            onDblClick={(event) => {
              const first = firstClick.current;
              isolate(
                id,
                event.detail >= 2 && first?.id === id ? first.alone : alone,
              );
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter" && event.shiftKey) {
                event.preventDefault();
                if (!event.repeat) isolate(id, alone);
              }
            }}
          >
            <span
              class={
                style.mode === "bars"
                  ? "legend-line legend-square"
                  : "legend-line"
              }
              aria-hidden="true"
              style={{ backgroundColor: style.color }}
            />
            <span class="legend-label">{id}</span>
          </button>
        );
      })}
    </div>
  );
}
