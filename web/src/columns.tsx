import { useId } from "preact/hooks";
import { lineColumns, type Column, type Selection } from "./selection";
import "./columns.css";

type ColumnPanelProps = {
  columns: readonly Column[];
  summary: string;
  onEdit?: () => void;
  selection: Selection | null;
  onSelect: (next: Selection) => void;
  disabled?: boolean;
  colors?: ReadonlyMap<string, string>;
};

function ColumnInfo({ column, color }: { column: Column; color?: string }) {
  const { name, label, unit, type, min, max, count, missing } = column;
  return (
    <>
      <span class="column-label">
        {color && (
          <span class="column-swatch" style={{ backgroundColor: color }} />
        )}
        {label || name}
        {unit && <span class="column-unit"> ({unit})</span>}
      </span>
      {type === "string" ? (
        <span class="column-stats">Text</span>
      ) : (
        <span class="column-stats">
          <span>Min {min ?? "—"}</span>
          <span>Max {max ?? "—"}</span>
        </span>
      )}
      <span class="column-stats">
        <span>
          {count.toLocaleString("en-US")} {count === 1 ? "point" : "points"}
        </span>
        <span>{missing.toLocaleString("en-US")} missing</span>
      </span>
    </>
  );
}

export function ColumnPanel({
  columns,
  summary,
  onEdit,
  selection,
  onSelect,
  disabled = false,
  colors,
}: ColumnPanelProps) {
  const group = useId();
  const choices = lineColumns(columns);
  const plotted = new Set(selection?.y);

  function selectX(name: string) {
    if (!selection || name === selection.x) return;
    const y = selection.y.filter((series) => series !== name);
    // Moving the only Y to X swaps the axes if the old X can be a series.
    if (!y.length) {
      const other = choices.y.has(selection.x)
        ? selection.x
        : [...choices.y].find((series) => series !== name);
      if (!other) return;
      y.push(other);
    }
    onSelect({ x: name, y });
  }

  function toggleY(name: string) {
    if (!selection) return;
    const y = [...choices.y].filter((series) =>
      series === name ? !plotted.has(series) : plotted.has(series),
    );
    if (y.length) onSelect({ ...selection, y });
  }

  return (
    <section class="column-panel" aria-label="Quick Plot columns">
      <h2>
        Columns <span>{columns.length}</span>
      </h2>
      <p>{summary}</p>
      {onEdit && (
        <button
          class="edit-settings"
          disabled={disabled}
          aria-haspopup="dialog"
          onClick={onEdit}
        >
          Edit import settings
        </button>
      )}
      {selection &&
        columns.some(
          (column) => column.name === selection.x && column.type === "datetime",
        ) && (
          <label class="time-axis">
            X-axis labels
            <select
              disabled={disabled}
              value={selection.elapsed ? "elapsed" : "calendar"}
              onChange={(event) => {
                onSelect({
                  ...selection,
                  elapsed: event.currentTarget.value === "elapsed",
                });
              }}
            >
              <option value="calendar">Date and time</option>
              <option value="elapsed">Elapsed seconds</option>
            </select>
          </label>
        )}
      {selection ? (
        <div
          class="column-list"
          role="region"
          aria-label="Column selection"
          tabIndex={0}
        >
          <table>
            <thead>
              <tr>
                <th scope="col">Name and range</th>
                <th scope="col">X</th>
                <th scope="col">Y</th>
              </tr>
            </thead>
            <tbody>
              {columns.map((column) => {
                const { name, label } = column;
                const title =
                  label && label !== name ? label + " (" + name + ")" : name;
                const isX = name === selection.x;
                const isY = plotted.has(name);
                const lastY = isY && plotted.size === 1;
                return (
                  <tr key={name}>
                    <th scope="row" title={title}>
                      <ColumnInfo
                        column={column}
                        color={isY ? colors?.get(name) : undefined}
                      />
                    </th>
                    <td>
                      <label>
                        <input
                          type="radio"
                          name={group}
                          aria-label={"X axis " + title}
                          value={name}
                          checked={isX}
                          disabled={disabled || !choices.x.has(name)}
                          onChange={() => {
                            selectX(name);
                          }}
                        />
                      </label>
                    </td>
                    <td>
                      <label
                        title={
                          lastY
                            ? "Select another Y before removing this one."
                            : undefined
                        }
                      >
                        <input
                          type="checkbox"
                          aria-label={"Y series " + title}
                          value={name}
                          checked={isY}
                          disabled={
                            disabled || isX || lastY || !choices.y.has(name)
                          }
                          onChange={() => {
                            toggleY(name);
                          }}
                        />
                      </label>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      ) : (
        <p>
          Choose a file with a numeric or date-time X and at least one numeric
          Y.
        </p>
      )}
    </section>
  );
}
