import type { Column } from "./selection";

/** One entry per array, even for a matrix with millions of columns. */
export type TableArray = Pick<Column, "count" | "type"> &
  Partial<Omit<Column, "count" | "type">> & {
    path: string;
    displayed?: boolean;
    width?: number;
    coordinates?: boolean;
    coordinateUnit?: string;
    x?: { start: number; step: number; unit: string };
    integer?: boolean;
    readOnly?: boolean;
  };

export type TableKey = {
  path: string;
  index?: number;
  coordinate?: boolean;
};

export type TableEdit = {
  /** Empty for a paste into the blank column. */
  columns: TableKey[];
  row: number;
  text: string | null;
  /** The editor supplies one unquoted cell. A paste supplies TSV. */
  literal?: boolean;
  /** Optional name for the first new root array. */
  name?: string;
};

export const maxRows = 256;
export const maxColumns = 64;
export const maxText = 8 * 1024 * 1024;

export function checkSize(value: string) {
  if (
    value.length > maxText ||
    new TextEncoder().encode(value).length > maxText
  )
    throw new Error("E5007: the table limit is 8 MiB.");
}

export function cellText(value: string | number, type: Column["type"]) {
  if (
    type === "datetime" &&
    typeof value === "number" &&
    !Object.is(value, -0) &&
    Number.isInteger(value)
  ) {
    const date = new Date(value * 1000);
    if (date.getUTCFullYear() >= 0 && date.getUTCFullYear() <= 9999)
      return date.toISOString().replace(".000Z", "");
  }
  return Object.is(value, -0) ? "-0" : String(value);
}
