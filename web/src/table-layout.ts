import type { TableCells } from "./bridge";
import type { TableRange } from "./messages";
import {
  cellText,
  checkSize,
  maxColumns,
  maxRows,
  type TableArray,
  type TableKey,
} from "./table-data";

export type Field = {
  key?: TableKey;
  type: TableArray["type"];
  heading: string;
  name: string;
  count: number;
  readOnly: boolean;
};

// Expand only the visible part of a matrix. Keep one offset per array.
export class TableLayout {
  private starts: number[] = [];
  width = 0;
  height = 0;
  constructor(
    readonly arrays: TableArray[],
    readonly coordinates: boolean,
  ) {
    for (const a of arrays) {
      this.starts.push(this.width);
      this.height = Math.max(this.height, a.count);
      this.width += (a.width ?? 1) + (coordinates && a.coordinates ? 1 : 0);
    }
  }

  field(column: number): Field {
    if (column === this.width)
      return {
        type: "string",
        name: "New column",
        heading: "+ New column",
        count: 1,
        readOnly: false,
      };
    let lo = 0;
    let hi = this.arrays.length;
    while (lo < hi) {
      const mid = Math.floor((lo + hi) / 2);
      if ((this.starts[mid] ?? 0) <= column) lo = mid + 1;
      else hi = mid;
    }
    const array = this.arrays[lo - 1];
    const start = this.starts[lo - 1];
    if (!array || start === undefined || column >= this.width)
      throw new Error("Invalid column.");
    const path = array.path;
    // A displayed name such as energy can refer to root.scan.energy.
    // Keep the full path for arrays outside that folder, even at root.
    const name =
      array.displayed === false
        ? path
        : (array.name ?? path.replace(/^root\./, ""));
    const hasAxis = !!(this.coordinates && array.coordinates);
    const index = column - start - (hasAxis ? 1 : 0);
    if (index < 0) {
      const axis = name + (array.width === undefined ? " · x" : " · y");
      return {
        key: { path, coordinate: true },
        name: axis,
        type: "number",
        count: array.count,
        readOnly: true,
        heading:
          axis +
          (array.coordinateUnit ? " (" + array.coordinateUnit + ")" : ""),
      };
    }
    const matrix = array.width !== undefined;
    const title = matrix ? name + "[" + String(index) + ", ..]" : name;
    let heading = title;
    if (array.label && array.label !== name) heading += " · " + array.label;
    if (array.unit) heading += " (" + array.unit + ")";
    if (matrix && this.coordinates && array.x)
      heading +=
        " · x = " +
        String(array.x.start + index * array.x.step) +
        (array.x.unit ? " " + array.x.unit : "");
    return {
      key: matrix ? { path, index } : { path },
      type: array.type,
      name: title,
      count: array.count,
      readOnly: !!array.readOnly,
      heading,
    };
  }

  keys(column: number, count: number) {
    if (count > maxColumns) throw new Error("Select at most 64 columns.");
    const keys: TableKey[] = [];
    for (let i = column; i < Math.min(column + count, this.width); i++) {
      const key = this.field(i).key;
      if (key) keys.push(key);
    }
    return keys;
  }

  copy(range: TableRange, cells: TableCells) {
    if (
      range.rows > maxRows ||
      range.columns > maxColumns ||
      range.column + range.columns > this.width
    )
      throw new Error("Select up to 256 rows and 64 columns of data.");
    const types = Array.from(
      { length: range.columns },
      (_, j) => this.field(range.column + j).type,
    );
    const rows = Array.from({ length: range.rows }, (_, i) => {
      return Array.from({ length: range.columns }, (_, j) => {
        const value = cells[j]?.[i];
        if (value === undefined)
          throw new Error("Select cells inside the arrays.");
        if (value === null) return "";
        const text = cellText(value, types[j] ?? "number");
        return text === "" || /["\t\r\n]/.test(text)
          ? '"' + text.replaceAll('"', '""') + '"'
          : text;
      }).join("\t");
    });
    // Terminate the final record too, even if every field in it is missing.
    const text = rows.join("\n") + "\n";
    checkSize(text);
    return text;
  }
}
