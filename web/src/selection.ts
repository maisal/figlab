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

/** Put the unique name first so a long source label cannot hide it. */
export function columnHeading({ name, label }: Column) {
  return label && label !== name ? name + " · " + label : name;
}

export type Selection = {
  x: string;
  y: string[];
  elapsed?: boolean;
  bars?: "group" | "stack" | "count" | "histogram";
  order?: "data" | "name" | "value" | string[];
  bins?: number;
};

export function categoryAxis(selection: Selection) {
  return !!selection.bars && selection.bars !== "histogram";
}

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
  const categories = new Set(
    present.filter((c) => c.type === "string").map((c) => c.name),
  );
  return { x, y, categories };
}

export function defaultY(choices: Set<string>, x: string) {
  const y = [...choices].filter((name) => name !== x);
  return y.length <= 6 ? y : y.slice(0, 1);
}

export function categorySelection(
  columns: readonly Column[],
  x?: string,
): Selection | null {
  const choices = lineColumns(columns);
  const name = x ?? choices.categories.values().next().value;
  if (!name) return null;
  const y = defaultY(choices.y, name);
  const source = columns.find((col) => col.name === name);
  if (
    !y.length ||
    (source && (source.count - source.missing) * y.length > 100_000)
  )
    return { x: name, y: [], bars: "count" };
  return { x: name, y, bars: "group" };
}

export function initialSelection(columns: readonly Column[]): Selection | null {
  const choices = lineColumns(columns);
  const x = choices.x.values().next().value;
  if (x === undefined) {
    const category = categorySelection(columns);
    if (category) return category;
    const numeric = choices.y.values().next().value;
    return numeric ? { x: numeric, y: [], bars: "histogram", bins: 50 } : null;
  }
  return { x, y: defaultY(choices.y, x) };
}
