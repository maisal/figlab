/** The worker keeps the samples and sends only per-column summaries. */
export type Column = {
  name: string;
  label?: string | null;
  unit?: string | null;
  type: "number" | "datetime" | "string";
  min: number | string | null;
  max: number | string | null;
  /** Total rows, including missing samples. */
  count: number;
  missing: number;
  hasFinite?: boolean;
  /** First finite timestamp, in whole seconds since 1970. */
  origin?: number;
};

export type Selection = { x: string; y: string[]; elapsed?: boolean };

/** A numeric X needs another numeric column for Y. A date can only be X. */
export function lineColumns(columns: readonly Column[]) {
  const present = columns.filter(
    (column) => column.count > column.missing && column.hasFinite !== false,
  );
  const y = new Set(
    present
      .filter((column) => column.type === "number")
      .map((column) => column.name),
  );
  const x = new Set(
    present
      .filter((column) =>
        column.type === "datetime"
          ? y.size > 0
          : y.size > 1 && y.has(column.name),
      )
      .map((column) => column.name),
  );
  return { x, y };
}

export function initialSelection(columns: readonly Column[]): Selection | null {
  const choices = lineColumns(columns);
  const x = choices.x.values().next().value;
  if (x === undefined) return null;
  choices.y.delete(x);
  const y = [...choices.y];
  return { x, y: y.length <= 6 ? y : y.slice(0, 1) };
}
