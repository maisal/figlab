import { Text } from "@codemirror/state";
import { expect, it } from "vitest";
import { offsets, position } from "./editor-view";
import type { Analysis, Token } from "./language-messages";
import { atSource, historyCommands, incomplete, statements } from "./script";

function token(text: string, line: number, statement = line): Token {
  return {
    text,
    line,
    statement,
    role: "keyword",
    column: 1,
    end: 1 + text.length,
  };
}

it("translates Unicode and BOM positions between the lexer and CodeMirror", () => {
  const doc = Text.of(["\ufeffa\u{1f30c}b", "x\u0301\u{1f30d}"]);
  const offset = offsets(doc);
  for (const [at, line, column] of [
    [1, 1, 1],
    [4, 1, 3],
    [6, 2, 1],
    [8, 2, 3],
    [10, 2, 4],
    [2, 1, 2],
  ] as const) {
    expect(position(doc, at)).toEqual({ line, column });
    expect(offset({ line, column })).toBe(at);
  }
});

it("keeps a loop with its body and splits only at logical statements", () => {
  const text = "let a = 1\nfor i in 1..2 do\n    a += 1\nend\na +\n    2";
  const analysis: Analysis = {
    tokens: [
      token("let", 1),
      token("for", 2),
      token("a", 3),
      token("end", 4),
      token("a", 5),
      token("2", 6, 5),
    ],
    diagnostics: [],
  };
  expect(statements(text, analysis).map((command) => command.text)).toEqual([
    "let a = 1",
    "for i in 1..2 do\n    a += 1\nend",
    "a +\n    2",
  ]);
  expect(incomplete(analysis)).toBe(false);
  analysis.diagnostics.push({
    line: 2,
    column: 1,
    code: "E1010",
    message: "Unclosed loop",
  });
  expect(incomplete(analysis)).toBe(true);
  expect(statements(text, analysis)[1]?.syntax?.line).toBe(2);
  expect(incomplete({ tokens: [token('"("', 1)], diagnostics: [] })).toBe(
    false,
  );
  expect(incomplete({ tokens: [token("(", 1)], diagnostics: [] })).toBe(true);
});

it("maps runtime errors in a selection and keeps procedure locations", () => {
  const start = { line: 7, column: 9 };
  expect(atSource(new Error("1:4: E3001: missing"), "a.figc", start, 1)).toBe(
    "a.figc:7:12: E3001: missing",
  );
  expect(atSource(new Error("2:4: E3001: missing"), "a.figc", start, 3)).toBe(
    "a.figc:10:4: E3001: missing",
  );
  const nested = "procedures/f.figf:2:8: E4004: invalid type";
  expect(atSource(new Error(nested), "a.figc", start, 3)).toBe(nested);
});

it("recalls a complete canonical command and skips fit summaries", () => {
  expect(
    historyCommands(
      'fit y vs x\n    model=line\n    into=p\n// Fit summary\nexport g "g.svg"\n',
    ),
  ).toEqual(["fit y vs x\n    model=line\n    into=p", 'export g "g.svg"']);
});

it("stops at a layout error before a later invalid source", () => {
  const layout = { line: 2, column: 1, code: "E1002", message: "tab" };
  const result = statements("let a = 1\n\t\nlet b = 2\nsource abc def", {
    tokens: [token("let", 1), token("let", 3), token("source", 4)],
    diagnostics: [
      layout,
      { line: 4, column: 1, code: "E4003", message: "argument count" },
    ],
  });
  expect(result.map((s) => s.line)).toEqual([1, 2]);
  expect(result[1]?.syntax).toEqual(layout);
});
