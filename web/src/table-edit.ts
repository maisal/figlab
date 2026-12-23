import {
  checkSize,
  maxColumns,
  maxRows,
  type TableArray,
  type TableEdit,
} from "./table-data";

type Cell = string | null;

// An unquoted empty field is missing. Double quotes preserve empty text,
// quotes and line breaks. Only a separator can follow a closing quote.
function readTSV(text: string) {
  const columns: Cell[][] = [];
  let width = 0;
  let rows = 0;
  let offset = 0;
  do {
    if (++rows > maxRows) throw new Error("Paste at most 256 rows.");
    let count = 0;
    for (;;) {
      if (++count > maxColumns) throw new Error("Paste at most 64 columns.");
      const start = offset;
      let value: Cell;
      if (text[offset] === '"') {
        for (;;) {
          const quote = text.indexOf('"', offset + 1);
          if (quote < 0)
            throw new Error("Missing closing quote in the pasted cells.");
          offset = quote + 1;
          if (text[offset] !== '"') break;
        }
        value = text.slice(start + 1, offset - 1).replaceAll('""', '"');
      } else {
        while (offset < text.length && !"\t\r\n".includes(text.charAt(offset)))
          offset++;
        value = text.slice(start, offset) || null;
      }
      (columns[count - 1] ??= []).push(value);
      if (text[offset] !== "\t") break;
      offset++;
    }
    if (width && count !== width)
      throw new Error(
        "Paste a rectangle with the same number of cells in each row.",
      );
    width = count;
    if (offset === text.length) break;
    if (text[offset] === "\r") {
      offset++;
      if (text[offset] === "\n") offset++;
    } else if (text[offset] === "\n") offset++;
    else throw new Error("Unexpected text after a quoted cell.");
  } while (offset < text.length);
  return columns;
}

function numeric(value: Cell) {
  if (value === null) return "nan";
  const raw = value.trim();
  if (/^nan$/i.test(raw)) return "nan";
  if (/^[+-]?inf(?:inity)?$/i.test(raw))
    return raw.startsWith("-") ? "-inf" : "inf";
  if (!/^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/.test(raw)) return;
  const n = Number(raw);
  if (!Number.isFinite(n)) return;
  return Object.is(n, -0) ? "-0" : String(n);
}

function literal(value: Cell, array?: TableArray) {
  if (value !== null && array?.type === "datetime") {
    // Some saved time arrays use fractional epoch seconds. Never round
    // these to a millisecond in the editor or on the clipboard.
    const seconds = numeric(value);
    if (seconds !== undefined) return seconds;
    const stamp = value.replace(" ", "T");
    if (!/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d$/.test(stamp))
      throw new Error("Enter a date and time as YYYY-MM-DDTHH:MM:SS.");
    const t = new Date(stamp + "Z");
    if (!Number.isFinite(t.getTime()) || t.toISOString() !== stamp + ".000Z")
      throw new Error("Invalid calendar date or time.");
    return String(t.getTime() / 1000);
  }
  const text = numeric(value);
  if (text === undefined) throw new Error("E5008: expected a numeric value.");
  if (array?.integer && !Number.isSafeInteger(Number(text)))
    throw new Error("An integer column needs a safe integer.");
  return text;
}

function quote(value: Cell) {
  const encoded =
    value === null
      ? "\\N"
      : value
          .replaceAll("\\", "\\\\")
          .replaceAll("\t", "\\t")
          .replaceAll("\n", "\\n")
          .replaceAll("\r", "\\r")
          .replaceAll('"', '""');
  return '"' + encoded + '"';
}

function expression(values: Cell[], vector: boolean, array?: TableArray) {
  const strings = array
    ? array.type === "string"
    : values.some((v) => numeric(v) === undefined);
  if (strings) {
    const text = "textcells([" + values.map(quote).join(", ") + "])";
    return vector ? text : text + "[0]";
  }
  const text = values.map((v) => literal(v, array)).join(", ");
  return vector ? "[" + text + "]" : text;
}

/** Generate every assignment from the original clipboard before any write. */
export function tableCommands(
  edit: TableEdit,
  arrays: TableArray[],
  paths: string[],
) {
  const { text, columns, row } = edit;
  if (!Number.isSafeInteger(row) || row < 0 || columns.length > maxColumns)
    throw new Error("Invalid paste destination.");
  if (text !== null) checkSize(text);
  const values = edit.literal || text === null ? [[text]] : readTSV(text);
  const byPath = new Map(arrays.map((a) => [a.path, a]));
  const taken = new Map(paths.map((p) => [p.toLowerCase(), p]));
  let next = 1;
  const commands = values.map((cells, i) => {
    if (!columns.length) {
      if (row !== 0) throw new Error("Start a new column at index 0.");
      let name = i === 0 ? edit.name?.trim() : "";
      if (!name) {
        do {
          name = "column" + String(next++);
        } while (taken.has("root." + name));
      }
      if (!/^[a-zA-Z][a-zA-Z0-9_]{0,254}$/.test(name))
        throw new Error("E5006: invalid column name.");
      const path = "root." + name;
      const other = taken.get(path.toLowerCase());
      if (other === path) throw new Error("E3008: name exists.");
      if (other)
        throw new Error(
          "E3003: '" +
            name +
            "' differs only in case from '" +
            other.slice(5) +
            "' in the same folder.",
        );
      taken.set(path.toLowerCase(), path);
      return "array " + path + " = " + expression(cells, true);
    }
    const key = columns[i];
    if (!key) throw new Error("The paste extends past the last column.");
    const array = byPath.get(key.path);
    if (!array || key.coordinate || array.readOnly)
      throw new Error("This column is read only.");
    if (row + cells.length > array.count)
      throw new Error(
        "The paste extends past the last row of " + key.path + ".",
      );
    const index = key.index;
    if (
      array.width === undefined
        ? index !== undefined
        : index === undefined ||
          !Number.isSafeInteger(index) ||
          index < 0 ||
          index >= array.width
    )
      throw new Error("Invalid matrix column.");
    const vector =
      cells.length > 1 || (cells[0] === null && array.type === "string");
    const span =
      String(row) + (vector ? ".." + String(row + cells.length - 1) : "");
    const target =
      key.path +
      "[" +
      (index === undefined ? "" : String(index) + ", ") +
      span +
      "]";
    return target + " = " + expression(cells, vector, array);
  });
  return commands.join("\n") + "\n";
}
