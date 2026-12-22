import { useSignal } from "@preact/signals";
import { useEffect, useRef } from "preact/hooks";
import type { PlotBridge, Sample } from "./bridge";
import type { Overrides } from "./messages";
import { statusMessage } from "./status";
import "./import.css";

export type Source = { file: File; overrides?: Overrides };

type Props = {
  source: Source;
  session: Pick<PlotBridge, "inspect">;
  onClose: () => void;
  onImport: (next: Source) => void;
};

const choices = {
  sep: [
    "Delimiter",
    {
      comma: "Comma",
      tab: "Tab",
      semicolon: "Semicolon",
      whitespace: "Whitespace",
    },
  ],
  encoding: ["Encoding", { utf8: "UTF-8", shift_jis: "Shift_JIS" }],
  decimal: ["Decimal separator", { point: "Point", comma: "Comma" }],
  header: ["Header rows", { 0: "None", 1: "Names", 2: "Names and units" }],
} as const;

function read(form: HTMLFormElement): Overrides {
  const fields = new FormData(form);
  const field = (key: string) => {
    const value = fields.get(key);
    return typeof value === "string" ? value : "";
  };
  const options: Overrides = {};
  if (field("sep")) options.sep = field("sep") as Overrides["sep"];
  if (field("encoding"))
    options.encoding = field("encoding") as Overrides["encoding"];
  if (field("decimal"))
    options.decimal = field("decimal") as Overrides["decimal"];
  if (field("header")) options.header = Number(field("header"));
  if (field("skip")) options.skip = Number(field("skip"));
  if (field("commentsOff")) options.comment = "";
  else if (field("comment").trimStart())
    options.comment = field("comment").trimStart();
  if (field("emptyOnly")) options.missing = [];
  else if (field("missing").trim())
    options.missing = field("missing")
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean);
  if (field("names").trim())
    options.names = field("names")
      .trim()
      .split(/[\s,]+/);
  return options;
}

function Preview({ sample }: { sample: Sample }) {
  const { columns, cells, summary, partial } = sample;
  return (
    <>
      <p>
        {summary}
        {partial ? " · First 256 KiB only" : ""}
      </p>
      <div
        class="sample-scroll"
        tabIndex={0}
        role="region"
        aria-label="Sample rows"
      >
        <table aria-label="Import preview">
          <thead>
            <tr>
              {columns.map((column) => (
                <th scope="col" key={column.name}>
                  {column.name}
                  {column.unit && " (" + column.unit + ")"}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {cells[0]?.map((_, row) => (
              <tr key={row}>
                {columns.map((column, index) => {
                  const value = cells[index]?.[row];
                  const text =
                    value == null
                      ? "—"
                      : typeof value === "number" && column.type === "datetime"
                        ? new Date(value * 1000).toISOString().slice(0, 19)
                        : Object.is(value, -0)
                          ? "-0"
                          : String(value);
                  return (
                    <td key={column.name}>
                      {text.length > 256 ? text.slice(0, 256) + "…" : text}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}

export function ImportDialog({ source, session, onClose, onImport }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const original = source.overrides;
  const settings = useSignal<Overrides>(original ?? {});
  const sample = useSignal<Sample | null>(null);
  const error = useSignal("");
  const options = settings.value;
  useEffect(() => {
    dialog.current?.showModal();
  }, []);
  useEffect(() => {
    let active = true;
    const timer = setTimeout(() => {
      void session.inspect(source.file, options).then(
        (data) => {
          if (active) sample.value = data;
        },
        (reason: unknown) => {
          if (active) error.value = statusMessage(reason);
        },
      );
    }, 150);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [source, session, options, error, sample]);

  return (
    <dialog
      class="import-dialog"
      aria-labelledby="import-title"
      ref={dialog}
      onClose={onClose}
    >
      <h2 id="import-title">Import settings</h2>
      <p>{source.file.name} · Leave fields blank for automatic detection.</p>
      <form
        onInput={(event) => {
          sample.value = null;
          error.value = "";
          settings.value = read(event.currentTarget);
        }}
        onSubmit={(event) => {
          event.preventDefault();
          const overrides = read(event.currentTarget);
          onImport({
            file: source.file,
            overrides: Object.keys(overrides).length ? overrides : undefined,
          });
        }}
      >
        <div class="settings-grid">
          {Object.entries(choices).map(([key, [title, values]]) => (
            <label key={key}>
              {title}
              <select
                name={key}
                value={String(options[key as keyof typeof choices] ?? "")}
              >
                <option value="">Auto</option>
                {Object.entries(values).map(([value, label]) => (
                  <option key={value} value={value}>
                    {label}
                  </option>
                ))}
              </select>
            </label>
          ))}
          <label>
            Metadata lines to skip
            <input
              name="skip"
              type="number"
              min={0}
              max={source.file.size}
              placeholder="Auto"
              defaultValue={original?.skip}
            />
          </label>
          <div>
            <label>
              Comment prefix
              <input
                name="comment"
                placeholder="Auto"
                defaultValue={original?.comment}
                readOnly={options.comment === ""}
              />
            </label>
            <label class="toggle">
              <input
                type="checkbox"
                name="commentsOff"
                defaultChecked={original?.comment === ""}
              />
              No comments
            </label>
          </div>
          <div>
            <label>
              Missing values
              <textarea
                name="missing"
                rows={2}
                placeholder="One marker per line"
                defaultValue={original?.missing?.join("\n")}
                readOnly={options.missing?.length === 0}
              />
            </label>
            <label class="toggle">
              <input
                type="checkbox"
                name="emptyOnly"
                defaultChecked={original?.missing?.length === 0}
              />
              Empty fields only
            </label>
          </div>
          <label>
            Column names
            <textarea
              name="names"
              rows={2}
              placeholder="One per column, separated by spaces"
              defaultValue={original?.names?.join(" ")}
            />
          </label>
        </div>
        <section aria-live="polite">
          <h3>Preview</h3>
          {sample.value ? (
            <Preview sample={sample.value} />
          ) : error.value ? (
            <p class="error">{error.value}</p>
          ) : (
            <p>Reading sample…</p>
          )}
        </section>
        <div class="import-actions">
          <button
            type="button"
            class="secondary"
            onClick={() => dialog.current?.close()}
          >
            Cancel
          </button>
          <button type="submit">Reimport file</button>
        </div>
      </form>
    </dialog>
  );
}
