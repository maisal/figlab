import { expect, it } from "vitest";
import {
  cellText,
  maxText,
  type TableArray,
  type TableEdit,
} from "./table-data";
import { tableCommands } from "./table-edit";
import { TableLayout } from "./table-layout";

const arrays: TableArray[] = [
  { path: "root.rate", type: "number", count: 10_000_000 },
  { path: "root.tag", type: "string", count: 4 },
  { path: "root.when", type: "datetime", count: 3 },
  {
    path: "root.scan.grid",
    type: "number",
    width: 2,
    count: 3,
    coordinates: true,
    coordinateUnit: "s",
    x: { start: -2, step: 1, unit: "V" },
  },
  { path: "root.mask", type: "number", integer: true, count: 3 },
  { path: "root.complex", type: "number", readOnly: true, count: 3 },
];

const grid = new TableLayout(arrays, false);
function commands(
  column: number,
  row: number,
  text: string | null,
  options: Partial<TableEdit> = {},
) {
  return tableCommands(
    { columns: grid.keys(column, 64), row, text, ...options },
    arrays,
    arrays.map((a) => a.path),
  );
}

it("expands matrix axes and clips large tables to a window", () => {
  const layout = new TableLayout(
    [
      ...arrays,
      { path: "root.big", width: 10_000_000, count: 1, type: "number" },
    ],
    true,
  );
  expect(layout.height).toBe(10_000_000);
  expect(layout.width).toBe(10_000_008);
  expect(layout.field(3)).toMatchObject({
    readOnly: true,
    key: { path: "root.scan.grid", coordinate: true },
    heading: "scan.grid · y (s)",
  });
  expect(layout.field(5).heading).toBe("scan.grid[1, ..] · x = -1 V");
  expect(layout.keys(layout.width - 1, 64)).toEqual([
    { path: "root.big", index: 9_999_999 },
  ]);
  expect(() => commands(0, 0, "5", { columns: layout.keys(3, 1) })).toThrow(
    /read only/,
  );
  expect(() => commands(6, 0, "5")).toThrow(/read only/);
  expect(() => commands(3, 2, "1\n2")).toThrow(/last row/);
  expect(() =>
    commands(3, 0, "1", { columns: [{ path: "root.scan.grid", index: 2 }] }),
  ).toThrow(/matrix/);
});

it("distinguishes a displayed column from another array at the root", () => {
  const layout = new TableLayout(
    [
      {
        type: "number",
        count: 1,
        path: "root.scan.energy",
        name: "energy",
        displayed: true,
      },
      { type: "number", count: 1, path: "root.energy", displayed: false },
    ],
    false,
  );
  expect(layout.field(0).heading).toBe("energy");
  expect(layout.field(1).heading).toBe("root.energy");
  expect(layout.keys(0, 2)).toEqual([
    { path: "root.scan.energy" },
    { path: "root.energy" },
  ]);
});

it("builds inclusive assignments in x, y order from a whole rectangle", () => {
  expect(commands(0, 9_999_999, "-0")).toBe("root.rate[9999999] = -0\n");
  expect(commands(3, 1, "8\t.9\r\n+9\t-Inf\r\n")).toBe(
    "root.scan.grid[0, 1..2] = [8, 9]\nroot.scan.grid[1, 1..2] = [0.9, -inf]\n",
  );
  expect(commands(3, 0, "7\t8\t1")).toContain("root.mask[0] = 1");
  for (const value of ["0.5", "inf", "1e800", "9007199254740993", "1+2"])
    expect(() => commands(3, 0, "7\t8\t" + value)).toThrow();
});

it("distinguishes empty text, missing samples and escaped data in a copy and paste", () => {
  const cells = grid.copy({ row: 0, rows: 4, column: 0, columns: 2 }, [
    [-0, null, "-inf", 1.2345678901234567],
    ["", null, 'A\r\n"red"\tB', "\\N"],
  ]);
  expect(cells).toBe(
    '-0\t""\n\t\n-inf\t"A\r\n""red""\tB"\n1.2345678901234567\t\\N\n',
  );
  expect(commands(0, 0, cells)).toBe(
    "root.rate[0..3] = [-0, nan, -inf, 1.2345678901234567]\n" +
      'root.tag[0..3] = textcells(["", "\\N", "A\\r\\n""red""\\tB", "\\\\N"])\n',
  );
  expect(commands(1, 1, null)).toBe('root.tag[1..1] = textcells(["\\N"])\n');
  expect(commands(1, 1, "", { literal: true })).toBe(
    'root.tag[1] = textcells([""])[0]\n',
  );
  expect(commands(1, 1, 'a\n"b"', { literal: true })).toBe(
    'root.tag[1] = textcells(["a\\n""b"""])[0]\n',
  );
});

it("preserves UTC text and fractional seconds while rejecting invalid dates", () => {
  const special = grid.copy({ column: 2, columns: 1, row: 0, rows: 3 }, [
    [-0, "inf", "-inf"],
  ]);
  expect(special).toBe("-0\ninf\n-inf\n");
  expect(commands(2, 0, special)).toBe("root.when[0..2] = [-0, inf, -inf]\n");
  expect(cellText(-1, "datetime")).toBe("1969-12-31T23:59:59");
  expect(cellText(1700000000.125, "datetime")).toBe("1700000000.125");
  expect(
    commands(2, 0, "1969-12-31T23:59:59\n1970-01-01 00:00:00\n1700000000.125"),
  ).toBe("root.when[0..2] = [-1, 0, 1700000000.125]\n");
  expect(() => commands(2, 0, "2026-02-29T18:44:49")).toThrow(/calendar/);
  expect(() => commands(2, 0, "yesterday")).toThrow(/date and time/);
});

it("allocates unique names, infers each new column and never inserts pasted code", () => {
  expect(commands(grid.width, 0, "1\ta\n2\tb", { name: "Column1" })).toBe(
    'array root.Column1 = [1, 2]\narray root.column2 = textcells(["a", "b"])\n',
  );
  expect(commands(grid.width, 0, '"x""\nroot.rate[0] = 8"')).toBe(
    'array root.column1 = textcells(["x""\\nroot.rate[0] = 8"])\n',
  );
  expect(() => commands(grid.width, 0, "1", { name: "rAte" })).toThrow(
    /E3003.*rAte.*rate/,
  );
  expect(() => commands(grid.width, 0, "1", { name: "rate" })).toThrow(/E3008/);
  expect(() => commands(grid.width, 0, "1", { name: "x\nlet y" })).toThrow(
    /E5006/,
  );
  expect(() => commands(grid.width, 1, "1")).toThrow(/index 0/);
});

it("rejects malformed or oversized clipboard data as a unit", () => {
  for (const value of [
    '"oops',
    '"ok"x',
    "1\t2\n3",
    "1\n".repeat(257),
    "a\t".repeat(64),
  ])
    expect(() => commands(grid.width, 0, value)).toThrow();
  expect(() => commands(grid.width, 0, "é".repeat(maxText / 2 + 1))).toThrow(
    /E5007/,
  );
  expect(() =>
    grid.copy({ row: 0, rows: 2, column: 0, columns: 2 }, [[1, 2], [3]]),
  ).toThrow(/inside/);
});
