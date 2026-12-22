import { it, expect } from "vitest";
import { formatOrder, parseOrder } from "./bars";

it("allows a final line break while preserving exact category names", () => {
  const labels = [" Fe ", "a\nb", "Co", "a\\nb", "c\r\nd", "\\", "  "];
  expect(parseOrder(formatOrder(["Ni", ""]), 2)).toEqual(["Ni", ""]);
  const lines = formatOrder(labels);
  expect(lines.split("\n")).toHaveLength(labels.length);
  expect(parseOrder(lines)).toEqual(labels);
  expect(parseOrder(lines + "\n")).toEqual(labels);
  expect(parseOrder("Ni\r\nFe\r\n")).toEqual(["Ni", "Fe"]);
  expect(parseOrder("Ni\n\nFe")).toEqual(["Ni", "", "Fe"]);
});
