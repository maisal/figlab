import { useRef } from "preact/hooks";
import { defaultY, type Selection } from "./selection";

/** Keep a category on a single editable row, even for a literal backslash. */
export function formatOrder(labels: readonly string[]) {
  return labels
    .map((label) =>
      label
        .replaceAll("\\", "\\\\")
        .replaceAll("\r", "\\r")
        .replaceAll("\n", "\\n"),
    )
    .join("\n");
}

export function parseOrder(text: string, count = 0) {
  const lines = text.split(/\r?\n/u);
  if (lines.length > count && lines.at(-1) === "") lines.pop();
  return lines.map((line) =>
    line.replace(/\\[\\rn]/gu, (escape) =>
      escape === "\\n" ? "\n" : escape === "\\r" ? "\r" : "\\",
    ),
  );
}

type Props = {
  selection: Selection;
  onSelect: (next: Selection) => void;
  disabled: boolean;
  labels?: readonly string[];
  choices: { x: Set<string>; y: Set<string>; categories: Set<string> };
};

export function PlotControls({
  selection,
  choices,
  labels,
  onSelect,
  disabled,
}: Props) {
  const editor = useRef<HTMLDialogElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const bins = useRef<HTMLInputElement>(null);
  const { x, bars, order } = selection;
  const category = choices.categories.has(x);
  if (!category && !choices.y.has(x)) return null;
  const mode = (value: string) => {
    if (value === "histogram") {
      onSelect({ x, y: [], bars: value, bins: 50 });
    } else if (value === "line") {
      onSelect({ x, y: defaultY(choices.y, x) });
    } else if (value === "count") {
      onSelect({ x, y: [], bars: value, order });
    } else if (value === "group" || value === "stack") {
      onSelect({
        x,
        y: selection.y.length ? selection.y : defaultY(choices.y, x),
        bars: value,
        order,
      });
    }
  };
  return (
    <>
      <label class="time-axis">
        Chart type
        <select
          disabled={disabled}
          value={bars ?? "line"}
          onChange={(event) => {
            mode(event.currentTarget.value);
          }}
        >
          {category ? (
            <>
              <option value="group" disabled={!choices.y.size}>
                Grouped bars
              </option>
              <option value="stack" disabled={!choices.y.size}>
                Stacked bars
              </option>
              <option value="count">Category counts</option>
            </>
          ) : (
            <>
              <option value="line" disabled={!choices.x.has(x)}>
                Lines
              </option>
              <option value="histogram">Histogram</option>
            </>
          )}
        </select>
      </label>
      {category && (
        <>
          <label class="time-axis">
            Category order
            <select
              disabled={disabled}
              value={Array.isArray(order) ? "custom" : (order ?? "data")}
              onChange={(event) => {
                const selected = event.currentTarget;
                const value = selected.value;
                if (value === "custom") {
                  selected.value = Array.isArray(order)
                    ? "custom"
                    : (order ?? "data");
                  if (field.current)
                    field.current.value = formatOrder(labels ?? []);
                  editor.current?.showModal();
                }
                if (value === "name" || value === "data" || value === "value")
                  onSelect({ ...selection, order: value });
              }}
            >
              <option value="data">First seen</option>
              <option value="name">Name</option>
              <option value="value">Value ↓</option>
              <option value="custom">Custom</option>
            </select>
          </label>
          {Array.isArray(order) && (
            <button
              class="edit-settings"
              disabled={disabled}
              onClick={() => {
                if (field.current) field.current.value = formatOrder(order);
                editor.current?.showModal();
              }}
            >
              Edit order
            </button>
          )}
          <dialog
            ref={editor}
            class="category-editor"
            aria-label="Custom order"
          >
            <h2>Custom order</h2>
            <form
              method="dialog"
              onSubmit={(event) => {
                const names =
                  field.current &&
                  parseOrder(field.current.value, labels?.length);
                if (event.submitter?.getAttribute("value") === "apply" && names)
                  onSelect({ ...selection, order: names });
              }}
            >
              <label>
                List each category once, one per line. Use <code>{"\\n"}</code>{" "}
                for a line break, <code>{"\\r"}</code> for a carriage return and{" "}
                <code>{"\\\\"}</code> for a backslash.
                <textarea ref={field} rows={8} spellcheck={false} />
              </label>
              <button class="secondary" value="cancel">
                Cancel
              </button>
              <button value="apply">Apply order</button>
            </form>
          </dialog>
        </>
      )}
      {bars === "histogram" && (
        <form
          class="time-axis bins"
          onSubmit={(event) => {
            event.preventDefault();
            if (bins.current)
              onSelect({ ...selection, bins: bins.current.valueAsNumber });
          }}
        >
          <label>
            Bins{" "}
            <input
              key={x + String(selection.bins)}
              ref={bins}
              type="number"
              min="1"
              max="100000"
              defaultValue={selection.bins}
              disabled={disabled}
              required
            />
          </label>
          <button type="submit" class="secondary" disabled={disabled}>
            Update
          </button>
        </form>
      )}
    </>
  );
}
