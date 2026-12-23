/** The worker uses local array names. Range endpoints are inclusive, in
 * data units (elapsed seconds for a date-time column), even on a log axis. */
export type FitRequest = {
  x: string;
  y: string;
  model: string;
  range: [number, number];
  sigma?: string;
  initial?: number[];
  preview?: boolean;
};

export type FitRow = {
  name: string;
  value: number;
  error: number | null;
  unit: string;
};

export type FitResult = {
  model: string;
  series?: string;
  range: [number, number];
  initial: number[];
  parameters: FitRow[];
  derived: FitRow[];
  chisq?: number | null;
  chisqRed: number | null;
  npts: number;
  iterations: number;
  converged: boolean;
  /** Alternating x and y. A null y breaks the curve. */
  curve: (number | null)[];
  preview?: boolean;
};

export function fitUnit(unit: string, x: string, y: string) {
  if (unit === "x") return x;
  if (unit === "y") return y;
  if (unit === "1/x" && x) return "1/" + x;
  if (x && y) {
    if (unit === "x*y") return y + "·" + x;
    if (unit.startsWith("y/x")) return y + "/" + x + unit.slice(3);
  }
  return "";
}

export function compact(value: number) {
  const short = value.toPrecision(6);
  return Number.isFinite(Number(short)) ? String(Number(short)) : short;
}

/** Round the error to two significant digits. The value ends at the same
 * place, including when the rounded error carries into another decade. */
export function fitDigits(value: number, error: number | null) {
  if (error === null || !Number.isFinite(error) || error <= 0)
    return [compact(value), error === 0 ? "0" : "—"] as const;
  const rounded = error.toExponential(1);
  const place = Number(rounded.split("e")[1]) - 1;
  function format(v: number) {
    if (place >= -8 && place <= 0 && Math.abs(v) < 1e12)
      return v.toFixed(-place);
    if (place > 0 && place <= 8 && Math.abs(v) < 1e12) {
      const step = 10 ** place;
      return String(Math.sign(v) * Math.round(Math.abs(v) / step) * step);
    }
    if (v === 0) return "0";
    const exponent = Number(v.toExponential().split("e")[1]);
    if (exponent < place)
      return Math.abs(v) < 0.5 * 10 ** place
        ? "0"
        : String(Math.sign(v)) + "e" + String(place);
    return v.toExponential(Math.min(16, exponent - place));
  }
  const uncertainty = place < -8 || place > 8 ? rounded : format(error);
  return [format(value), uncertainty] as const;
}

/** Keep the original numbers for further calculations in a spreadsheet. */
export function fitText(rows: FitRow[], x: string, y: string) {
  const lines = rows.map((row) => {
    // Units come from the file. Keep them in one plain-text cell.
    const unit = fitUnit(row.unit, x, y).replace(/[\t\r\n]/g, " ");
    const text = /^\s*[=+@-]/.test(unit) ? "'" + unit : unit;
    return [row.name, row.value, row.error ?? "", text].join("\t");
  });
  return ["name\tvalue\terror\tunit", ...lines].join("\n");
}
