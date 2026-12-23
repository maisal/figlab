import { signal, useSignal, type Signal } from "@preact/signals";
import { useCallback, useLayoutEffect, useMemo, useRef } from "preact/hooks";
import { entries } from "../../spec/commands.json";
import { Formula } from "./formula";
import {
  compact,
  fitDigits,
  fitText,
  fitUnit,
  type FitRequest,
  type FitResult,
} from "./fit";
import { columnHeading, type Column } from "./selection";
import "./fit-panel.css";

type Props = {
  columns: Column[];
  x: string;
  series: string[];
  range: [number, number] | null;
  selected: boolean;
  onClear: () => void;
  request: (options: FitRequest, signal: AbortSignal) => Promise<FitResult>;
  onResult: (result: FitResult | null) => void;
  disabled: boolean;
};

type Model = {
  name: string;
  body: string;
  doc: string;
  params: { name: string; unit?: string; doc: string; constraint?: string }[];
  guess?: string;
  derived?: { name: string; expr: string; doc: string; unit?: string }[];
  examples?: string[];
};

const models = entries.filter((entry) => entry.kind === "model") as Model[];
// Keep the last choice at the top across files in the same session.
let lastModel = "";

type Units = { xUnit: string; yUnit: string };

function Results({
  fit,
  xUnit,
  yUnit,
  onEdit,
}: Units & { fit: FitResult; onEdit: () => void }) {
  const message = useSignal("");
  const rows = [...fit.parameters, ...fit.derived];
  async function copy() {
    try {
      await navigator.clipboard.writeText(fitText(rows, xUnit, yUnit));
      message.value = "Copied as TSV.";
    } catch {
      message.value = "Could not copy the fit results.";
    }
  }
  return (
    <>
      <p class={fit.converged ? "fit-ok" : "error"} aria-live="polite">
        {fit.converged ? "Converged" : "Did not converge"}
        {" · "}
        {fit.iterations} {fit.iterations === 1 ? "iteration" : "iterations"}
        {" · "}χ²<sub>red</sub>{" "}
        {fit.chisqRed === null ? "—" : compact(fit.chisqRed)}
      </p>
      {!fit.converged && (
        <p>Adjust the range or edit the initial values and retry.</p>
      )}
      <table aria-label="Fit parameters">
        <thead>
          <tr>
            <th>Parameter</th>
            <th>Value ± error</th>
            <th>Unit</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row, i) => {
            const [value, error] = fitDigits(row.value, row.error);
            return (
              <tr
                key={row.name}
                class={i === fit.parameters.length ? "derived" : ""}
              >
                <th scope="row">{row.name}</th>
                <td>
                  {value} ± {error}
                </td>
                <td>{fitUnit(row.unit, xUnit, yUnit)}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <div class="fit-actions">
        <button
          type="button"
          onClick={() => {
            void copy();
          }}
        >
          Copy
        </button>
        <button type="button" class="secondary" onClick={onEdit}>
          Edit initial values
        </button>
      </div>
      {message.value && <p role="status">{message.value}</p>}
    </>
  );
}

type RunProps = Units &
  Pick<Props, "request" | "onResult" | "disabled"> & {
    options: FitRequest;
    draft: Signal<string[] | null>;
    lastRun: { current: string | null };
    model: Model;
  };

// The key changes with the data selection, model, weights or range.
// Closing this component invalidates all its pending requests.
function FitRun(props: RunProps) {
  const { model, disabled, xUnit, yUnit, lastRun } = props;
  const latest = useRef(props);
  const version = useRef(0);
  const started = useRef(false);
  const result = useSignal<FitResult | null>(null);
  const { draft } = props;
  const busy = useSignal(!draft.peek());
  const error = useSignal("");
  const previousError = useRef("");
  const preview = useSignal(false);
  const pending = useRef<AbortController | null>(null);
  useLayoutEffect(() => {
    latest.current = props;
  }, [props]);

  const submit = useCallback(
    async (initial?: number[], show = false) => {
      started.current = true;
      pending.current?.abort();
      const controller = new AbortController();
      pending.current = controller;
      const id = ++version.current;
      const { request, options } = latest.current;
      busy.value = true;
      error.value = "";
      try {
        const response = await request(
          {
            ...options,
            ...(initial && { initial }),
            ...(show && { preview: true }),
          },
          controller.signal,
        );
        if (id !== version.current) return;
        const next = { ...response, series: options.y };
        preview.value = show;
        if (!show) {
          draft.value = null;
          result.value = next;
        }
        latest.current.onResult(next);
      } catch (reason) {
        if (id !== version.current) return;
        error.value =
          reason instanceof Error
            ? reason.message
            : "Could not fit this range.";
      } finally {
        if (id === version.current) busy.value = false;
      }
    },
    [busy, draft, error, preview, result],
  );

  useLayoutEffect(() => {
    if (disabled || started.current || draft.peek()) return;
    // Only wait when the range is changing on the same series and model.
    const { x, y, model, sigma } = latest.current.options;
    const key = JSON.stringify([x, y, model, sigma]);
    const timer = setTimeout(
      () => {
        lastRun.current = key;
        void submit();
      },
      lastRun.current === key ? 50 : 0,
    );
    return () => {
      clearTimeout(timer);
    };
  }, [disabled, draft, lastRun, submit]);

  useLayoutEffect(
    () => () => {
      version.current++;
      pending.current?.abort();
      latest.current.onResult(null);
    },
    [],
  );

  function edit() {
    const start = result.peek()?.initial;
    previousError.current = error.peek();
    draft.value = model.params.map((_, i) => start?.[i]?.toString() ?? "");
    error.value = "";
  }

  function restore() {
    version.current++;
    pending.current?.abort();
    busy.value = false;
    preview.value = false;
    latest.current.onResult(result.peek());
  }

  const fit = result.value;
  const fields = draft.value;
  const initial = fields?.map((v) => (v.trim() ? Number(v) : NaN));
  const valid = initial?.every(Number.isFinite);
  return (
    <>
      {busy.value && <p role="status">Fitting…</p>}
      {error.value && (
        <p class="error" role="alert">
          {error.value}
        </p>
      )}
      {fields ? (
        <>
          <div class="fit-fields">
            {model.params.map((param, i) => (
              <label key={param.name} title={param.doc}>
                <span>{param.name}</span>
                <input
                  type="number"
                  step="any"
                  aria-label={"Initial " + param.name}
                  value={fields[i]}
                  onInput={(event) => {
                    if (preview.peek() || busy.peek()) restore();
                    draft.value = (draft.peek() ?? fields).with(
                      i,
                      event.currentTarget.value,
                    );
                    error.value = "";
                  }}
                />
                <span>{fitUnit(param.unit ?? "", xUnit, yUnit)}</span>
              </label>
            ))}
          </div>
          <p>
            {!valid
              ? "Enter a finite number for every parameter."
              : preview.value
                ? "Showing the initial curve."
                : "Preview the initial curve or retry the fit."}
          </p>
          <div class="fit-actions">
            <button
              type="button"
              disabled={!valid || busy.value}
              onClick={() => {
                void submit(initial);
              }}
            >
              Retry
            </button>
            <button
              type="button"
              class="secondary"
              disabled={!valid || busy.value}
              onClick={() => {
                void submit(initial, true);
              }}
            >
              Preview
            </button>
            <button
              type="button"
              class="secondary"
              onClick={() => {
                restore();
                draft.value = null;
                error.value = previousError.current;
                // A moved range has no previous fit to restore.
                if (!result.peek() && !previousError.current) {
                  void submit();
                }
              }}
            >
              Cancel
            </button>
          </div>
        </>
      ) : fit ? (
        <>
          <p>
            {fit.npts.toLocaleString("en-US")}{" "}
            {fit.npts === 1 ? "point" : "points"}
          </p>
          <Results fit={fit} xUnit={xUnit} yUnit={yUnit} onEdit={edit} />
        </>
      ) : (
        !busy.value && (
          <button type="button" class="secondary" onClick={edit}>
            Edit initial values
          </button>
        )
      )}
    </>
  );
}

function interval(range: [number, number]) {
  const labels = range.map(compact);
  return (labels[0] === labels[1] ? range : labels).join(" … ");
}

export function FitPanel(props: Props) {
  const { x, series, range, selected, columns, disabled, onClear } = props;
  const chosen = useSignal("");
  const lastRun = useRef<string | null>(null);
  const target = useSignal("");
  const weights = useSignal<{
    x: string;
    y: string | undefined;
    column: string;
  } | null>(null);
  const model = models.find((item) => item.name === chosen.value);
  const last = models.find((item) => item.name === lastModel);
  const ordered = last ? [last, ...models.filter((m) => m !== last)] : models;
  const y = series.includes(target.value) ? target.value : series[0];
  const byName = useMemo(
    () => new Map(columns.map((c) => [c.name, c])),
    [columns],
  );
  const xColumn = byName.get(x);
  const yColumn = y ? byName.get(y) : undefined;
  const datetime = xColumn?.type === "datetime";
  const xUnit = datetime ? "s" : (xColumn?.unit ?? "");
  const available = yColumn && xColumn && xColumn.type !== "string";
  const errors = model
    ? columns.filter(
        (c) =>
          c.type === "number" &&
          c.name !== x &&
          c.name !== y &&
          c.count > c.missing &&
          c.hasFinite !== false,
      )
    : [];
  const picked = weights.value;
  const sigma =
    picked?.x === x && picked.y === y
      ? errors.find((c) => c.name === picked.column)?.name
      : undefined;
  // Keep edited starts while navigating. Discard them on a new target.
  const targetKey = JSON.stringify([x, y, model?.name, sigma]);
  const editor = useMemo(
    () => ({ key: targetKey, draft: signal<string[] | null>(null) }),
    [targetKey],
  );
  return (
    <section class="fit-panel" aria-label="Quick Fit">
      <h2>Quick Fit</h2>
      <fieldset disabled={disabled || !available}>
        <div class="fit-controls">
          <label>
            Model
            <select
              aria-label="Fit model"
              value={chosen.value}
              onChange={(event) => {
                lastRun.current = null;
                chosen.value = event.currentTarget.value;
                if (chosen.value) lastModel = chosen.value;
              }}
            >
              <option value="">Off</option>
              {ordered.map((item) => (
                <option key={item.name} value={item.name} title={item.doc}>
                  {item.name}
                </option>
              ))}
            </select>
          </label>
          <label>
            Series
            <select
              aria-label="Fit series"
              value={y ?? ""}
              onChange={(event) => {
                target.value = event.currentTarget.value;
                weights.value = null;
              }}
            >
              {series.map((name) => {
                const column = byName.get(name);
                return (
                  <option key={name} value={name}>
                    {column ? columnHeading(column) : name}
                  </option>
                );
              })}
            </select>
          </label>
        </div>
        {!available ? (
          <p>
            {xColumn?.type === "string"
              ? "Fitting needs a numeric or date-time X."
              : "Show a series to fit it."}
          </p>
        ) : (
          <>
            {model && errors.length > 0 && (
              <label class="fit-weights">
                Weights
                <select
                  aria-label="Fit weights"
                  value={sigma ?? ""}
                  onChange={(event) => {
                    weights.value = { x, y, column: event.currentTarget.value };
                  }}
                >
                  <option value="">Unweighted</option>
                  {errors.map((c) => (
                    <option key={c.name} value={c.name}>
                      σ · {columnHeading(c)}
                    </option>
                  ))}
                </select>
              </label>
            )}
            {selected || model ? (
              <div class="fit-range">
                {range && (
                  <span>
                    {selected ? "Selected" : "Visible"}{" "}
                    {datetime ? "time" : "X"} · {interval(range)} {xUnit}
                  </span>
                )}
                {selected && (
                  <button type="button" class="secondary" onClick={onClear}>
                    Use visible range
                  </button>
                )}
              </div>
            ) : null}
            {!selected && (
              <p>
                Hold <kbd>F</kbd> and drag on the plot to select a range.
              </p>
            )}
            {model && y && range && (
              <FitRun
                key={JSON.stringify([editor.key, ...range])}
                draft={editor.draft}
                lastRun={lastRun}
                options={{
                  x,
                  y,
                  model: model.name,
                  range,
                  ...(sigma && { sigma }),
                }}
                model={model}
                xUnit={xUnit}
                yUnit={yColumn.unit ?? ""}
                disabled={disabled}
                request={props.request}
                onResult={props.onResult}
              />
            )}
            {model && (
              <details>
                <summary>Model details</summary>
                <p>{model.doc}</p>
                <Formula body={model.body} />
                <code>{model.body}</code>
                <p>
                  Units use x for the horizontal data and y for the fitted data.
                </p>
                {model.params.map((p) => (
                  <p key={p.name}>
                    <strong>{p.name}</strong>
                    {p.unit && " (unit " + p.unit + ")"} · {p.doc}{" "}
                    {p.constraint}
                  </p>
                ))}
                {model.guess && (
                  <p>
                    <strong>Initial estimates</strong> · {model.guess}
                  </p>
                )}
                {model.derived?.map((d) => (
                  <p key={d.name}>
                    <strong>{d.name}</strong> = {d.expr}
                    {d.unit && " (unit " + d.unit + ")"} · {d.doc}
                  </p>
                ))}
                {model.examples?.map((example) => (
                  <code key={example}>{example}</code>
                ))}
              </details>
            )}
          </>
        )}
      </fieldset>
    </section>
  );
}
