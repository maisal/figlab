import { colors, topics, type Topic, type Field } from "./catalog";
import type {
  Analysis,
  DocumentQuery,
  Entry,
  Inspection,
  NameIndex,
  Position,
  Suggestion,
  Token,
} from "./language-messages";

const items = (names: string[], kind: string): Suggestion[] =>
  names.map((label) => ({ label, kind }));
const builtins: Suggestion[] = topics.map((topic) => ({
  label: topic.name,
  kind: topic.kind,
  topic,
}));

function topicsFor(index: NameIndex, kind: "function" | "model" | "topic") {
  const results = builtins.filter((t) => kind === "topic" || t.kind === kind);
  for (const entry of index.entries) {
    if (
      entry.kind === "function" &&
      (kind !== "model" || (entry.params.length && entry.inputs.length === 1))
    )
      results.push({
        label: entry.path,
        kind: kind === "model" ? "model" : "function",
        entry,
      });
  }
  return results;
}

function members(entries: Entry[], folders: string[], field?: Field) {
  const result = new Map<string, Suggestion>();
  const parents = new Set(folders);
  const types = [field?.type].flat();
  for (const entry of entries) {
    const at = entry.path.lastIndexOf(".");
    if (entry.kind === "function" || !parents.has(entry.path.slice(0, at)))
      continue;
    if (entry.kind !== "folder" && types.includes("folder")) continue;
    if (
      entry.kind === "variable" &&
      types.includes("array") &&
      !types.includes(entry.type)
    )
      continue;
    if (
      entry.kind === "array" &&
      field?.dims &&
      !field.dims.includes(entry.shape.length)
    )
      continue;
    const label = entry.path.slice(at + 1);
    result.set(label, { label, kind: entry.kind, entry });
  }
  return [...result.values()];
}

function absolute(path: string, index: NameIndex) {
  return path === "root" || path.startsWith("root.")
    ? path
    : index.folder + "." + path;
}

// Resolve a trailing path, including folder loop variables still in scope.
// A loop can cover several subfolders. Show each possible member once.
function folders(path: string, prior: Token[], index: NameIndex): string[] {
  const loops: Token[][] = [];
  let statement = 0;
  for (const token of prior) {
    if (statement !== token.statement) {
      statement = token.statement;
      if (token.text === "for") loops.push([]);
      if (token.text === "end") loops.pop();
    }
    const current = loops.at(-1);
    if (current && (!current.length || current[0]?.statement === statement))
      current.push(token);
  }

  // An inner loop's collection can refer to any enclosing folder variable.
  const bindings = new Map<string, string[]>();
  function resolve(reference: string) {
    const [name = "", ...tail] = reference.split(".");
    const matches = bindings.get(name);
    if (!matches) return [absolute(reference, index)];
    return matches.map((folder) => [folder, ...tail].join("."));
  }

  for (const loop of loops) {
    const variable = loop[1]?.text;
    if (!variable || loop[3]?.text !== "folders") continue;
    const end = loop.findIndex((t) => t.text === ")");
    if (end < 6) continue;
    const parent = loop
      .slice(5, end)
      .map((t) => t.text)
      .join("");
    const parents = new Set(resolve(parent));
    const children = index.entries.filter(
      (e) =>
        e.kind === "folder" &&
        parents.has(e.path.slice(0, e.path.lastIndexOf("."))),
    );
    bindings.set(
      variable,
      children.map((e) => e.path),
    );
  }
  return resolve(path);
}

function expressions(index: NameIndex, before: Token[], functionFile: boolean) {
  const values = functionFile
    ? items(
        before
          .slice(
            3,
            before.findIndex((t) => t.text === ")"),
          )
          .filter((t) => t.role === "name")
          .map((t) => t.text),
        "argument",
      )
    : members(index.entries, [index.folder]);
  return [...topicsFor(index, "function"), ...values];
}

// Consume only complete positional arguments. An index or a parenthesized
// expression can contain commas, dots and equals signs of its own.
function nextArgument(before: Token[], command: Topic) {
  let position = 0;
  let depth = 0;
  for (let i = 1; i < before.length; i++) {
    const token = before[i];
    if (!token) break;
    if (token.role === "option") return;
    const text = token.text;
    if (text === "]" || text === ")") depth--;
    else {
      if (
        !depth &&
        ![".", "[", "vs", "-"].includes(text) &&
        before[i - 1]?.text !== "."
      )
        position++;
      if (text === "[" || text === "(") depth++;
    }
  }
  return command.args?.[position];
}

function values(field: Field, index: NameIndex, before: Token[]): Suggestion[] {
  const types = [field.type].flat();
  if (field.type === "source") return items(index.sources ?? [], "source");
  if (field.type === "graph")
    return items(Object.keys(index.graphs ?? {}), "graph");
  if (field.type === "trace") {
    const graph = before[1]?.text;
    const traces =
      index.graphs && graph && Object.hasOwn(index.graphs, graph)
        ? index.graphs[graph]
        : undefined;
    return items(traces ?? [], "trace");
  }
  if (types.includes("topic")) return topicsFor(index, "topic");
  if (types.includes("model")) return topicsFor(index, "model");
  if (types.includes("color")) return items(Object.keys(colors), "color");
  if (types.includes("length")) return items(["mm", "cm", "in", "pt"], "unit");
  if (types.includes("bool")) return items(["true", "false"], "keyword");
  if (field.values) return items(field.values, "value");
  if (types.some((t) => ["ref", "folder", "array"].includes(t)))
    return members(index.entries, [index.folder], field);
  if (types.some((t) => ["number", "string", "range", "integer"].includes(t)))
    return expressions(index, before, false);
  return [];
}

function parameters(line: Token[], index: NameIndex): Suggestion[] {
  const at = line.findIndex((t) => t.role === "option" && t.text === "model");
  if (at < 0) return [];
  const model = topicsFor(index, "model").find(
    (m) => m.label === line[at + 2]?.text,
  );
  if (!model) return [];
  const names =
    model.topic?.params?.map((p) => p.name) ??
    (model.entry?.kind === "function" ? model.entry.params : []);
  return items(names, "parameter").map((item) => ({
    ...item,
    topic: model.topic,
    entry: model.entry,
  }));
}

// Rust marks option names only at the top level of a command. Within
// an option, only separators at the outer record or list introduce a fit
// parameter. A nested call or index can contain its own commas and names.
function optionContext(command: Topic, before: Token[]) {
  const start = before.findLastIndex((t) => t.role === "option");
  if (start < 0 || before[start + 1]?.text !== "=") return;
  const field = command.options?.find((f) => f.name === before[start]?.text);
  if (!field) return;
  const value = before.slice(start + 2);
  const fitParameters =
    command.name === "fit" &&
    ["init", "fix", "bounds"].includes(field.name) &&
    value[0]?.text === (field.name === "fix" ? "[" : "(");
  let depth = 0;
  let parameter = false;
  const used = new Set<string>();
  for (const token of value) {
    if (parameter && token.role === "name") used.add(token.text);
    const text = token.text;
    parameter =
      fitParameters && (token === value[0] || (depth === 1 && text === ","));
    if (text === "(" || text === "[") depth++;
    if (text === ")" || text === "]") depth--;
  }
  return { field, value, parameter, used, depth };
}

function needsOperand(token: Token | undefined) {
  return (
    token &&
    [
      "=",
      "+",
      "-",
      "*",
      "/",
      "^",
      "..",
      "==",
      "!=",
      "<",
      ">",
      "<=",
      ">=",
      "and",
      "or",
      "not",
      "if",
      "then",
      "else",
    ].includes(token.text)
  );
}

function optionState(line: Token[]) {
  const used = new Map<string, string | undefined>();
  let vs = false;
  for (const [i, token] of line.entries()) {
    if (token.role === "option") used.set(token.text, line[i + 2]?.text);
    else if (used.size === 0 && i >= 3 && token.text === "vs") vs = true;
  }
  return { used, vs };
}

// Apply the same combinations as checker/replay.rs. Include options on
// either side of the cursor when replacing a value in an existing command.
function optionValues(
  field: Field,
  index: NameIndex,
  before: Token[],
  line: Token[],
) {
  const choices = values(field, index, before);
  if (!field.values) return choices;
  const { used, vs } = optionState(line);
  if (line[0]?.text === "plot") {
    if (field.name === "style" && (used.has("barmode") || used.has("bins")))
      return choices.filter((item) => item.label === "bars");
    if (field.name === "barmode") {
      if (used.has("style") && used.get("style") !== "bars") return [];
      return choices.filter(
        ({ label }) =>
          vs === (label === "group" || label === "stack") &&
          (!used.has("bins") || label === "histogram"),
      );
    }
  }
  if (line[0]?.text === "axis") {
    if (field.name === "time") {
      if (line[2]?.text !== "bottom") return [];
      if (used.get("scale") === "log")
        return choices.filter((item) => item.label !== "calendar");
    }
    if (field.name === "scale" && used.get("time") === "calendar")
      return choices.filter((item) => item.label !== "log");
  }
  return choices;
}

function unusedOptions(command: Topic, line: Token[]) {
  const { used, vs } = optionState(line);
  return (command.options ?? [])
    .filter(({ name }) => {
      if (used.has(name)) return false;
      if (command.name === "axis") {
        const position = line[2]?.text;
        if (name === "time") return position === "bottom";
        const view = ["xscale", "yscale", "xlimits", "ylimits", "hidden"];
        return view.includes(name) === (position === "both");
      }
      if (command.name === "plot" && (name === "barmode" || name === "bins")) {
        if (used.has("style") && used.get("style") !== "bars") return false;
        if (name === "bins" && vs) return false;
        if (name === "bins" && used.has("barmode"))
          return used.get("barmode") === "histogram";
      }
      if (command.name === "style" && name === "overlay")
        return line[3]?.text !== "[";
      return true;
    })
    .map((field) => ({ label: field.name, kind: "option", field }));
}

function candidates(
  before: Token[],
  line: Token[],
  prior: Token[],
  index: NameIndex,
  functionFile: boolean,
) {
  if (!before.length) {
    if (functionFile) return items(["fn"], "keyword");
    return [
      ...items(["let", "array", "for"], "keyword"),
      ...builtins.filter((t) => t.kind === "command"),
    ];
  }
  const command = topics.find(
    (t) => t.kind === "command" && t.name === before[0]?.text,
  );
  const last = before.at(-1);
  if (last?.text === "." && !functionFile) {
    let start = before.length - 2;
    while (start >= 2 && before[start - 1]?.text === ".") start -= 2;
    const path = before
      .slice(start, -1)
      .map((t) => t.text)
      .join("");
    const field =
      command &&
      (before[start - 1]?.text === "="
        ? command.options?.find((f) => f.name === before[start - 2]?.text)
        : nextArgument(before.slice(0, start), command));
    return members(index.entries, folders(path, prior, index), field);
  }
  if (!command) return expressions(index, before, functionFile);
  const option = optionContext(command, before);
  if (option) {
    const { field, value, parameter, used, depth } = option;
    const types = [field.type].flat();
    // Array options take expressions. Positional targets still need paths.
    if (!value.length && types.includes("array"))
      return [
        ...topicsFor(index, "function"),
        ...members(index.entries, [index.folder], field),
      ];
    // An open range can end here or take an upper bound (language.md 3.1).
    if (depth === 0 && last?.text === ".." && types.includes("range"))
      return [
        ...expressions(index, before, false),
        ...unusedOptions(command, line),
      ];
    if (
      !value.length ||
      (field.type === "length" && value.length === 1 && last?.role === "number")
    )
      return optionValues(field, index, before, line);
    if (parameter)
      return parameters(line, index).filter((p) => !used.has(p.label));
    if (depth > 0 || needsOperand(last))
      return expressions(index, before, false);
  }
  const arg = nextArgument(before, command);
  if (arg && (!arg.prefix || arg.prefix === last?.text)) {
    const choices = values(arg, index, before);
    if (!arg.optional || choices.length) return choices;
  }
  const options = unusedOptions(command, line);
  return arg?.prefix
    ? [...items([arg.prefix], "keyword"), ...options]
    : options;
}

function help(
  token: Token,
  line: Token[],
  prior: Token[],
  index: NameIndex,
): Suggestion | undefined {
  const position = line.indexOf(token);
  const command = topics.find(
    (t) => t.name === line[0]?.text && t.kind === "command",
  );
  if (token.role === "option") {
    const field = command?.options?.find((f) => f.name === token.text);
    if (field)
      return { label: token.text, kind: "option", field, topic: command };
    return;
  }
  if (token.role === "command")
    return builtins.find((t) => t.label === token.text);
  if (command) {
    const before = line.slice(0, position);
    const option = optionContext(command, before);
    if (option?.parameter)
      return parameters(line, index).find((p) => p.label === token.text);
    const field = option?.value.length
      ? undefined
      : (option?.field ?? nextArgument(before, command));
    if (field && (field.type === "topic" || field.type === "model"))
      return topicsFor(index, field.type).find((t) => t.label === token.text);
    // Graph and source declarations cannot refer to an array of the same name.
    if (
      field?.type === "name" &&
      (command.name === "graph" || command.name === "source")
    )
      return;
    if (
      field?.type === "graph" ||
      field?.type === "trace" ||
      field?.type === "source"
    )
      return values(field, index, before).find((t) => t.label === token.text);
    if (
      field &&
      (field.type === "color" || field.values?.includes(token.text))
    ) {
      const match = values(field, index, before).find(
        (item) => item.label === token.text,
      );
      return match && { ...match, field, topic: command };
    }
    if (field?.type === "enum") return;
  }
  if (line[position + 1]?.text === "(")
    return topicsFor(index, "function").find((t) => t.label === token.text);
  if (token.role !== "name" || line[0]?.text === "fn") return;
  let start = position;
  while (start >= 2 && line[start - 1]?.text === ".") start -= 2;
  const path =
    start === position
      ? ""
      : line
          .slice(start, position - 1)
          .map((t) => t.text)
          .join("");
  return members(
    index.entries,
    path ? folders(path, prior, index) : [index.folder],
  ).find((t) => t.label === token.text);
}

function statement(tokens: Token[], cursor: Position, source: string) {
  const here = tokens.find((t) => t.line === cursor.line);
  if (here) return here.statement;
  const last = tokens.findLast((t) => t.line < cursor.line);
  if (!last || last.text === "do" || last.text === "end") return cursor.line;
  const indent =
    (tokens.find((t) => t.statement === last.statement)?.column ?? 1) - 1;
  const lines = source.split("\n");
  const blank = lines.slice(last.line, cursor.line - 1).some((s) => !s.trim());
  return !blank && cursor.column - 1 > indent ? last.statement : cursor.line;
}

export function inspect(
  analysis: Analysis,
  query: DocumentQuery,
  index: NameIndex,
): Inspection {
  const { cursor, source, kind } = query;
  if (!cursor) return analysis;
  const { column, line } = cursor;
  const at = analysis.tokens.find(
    (t) => t.line === line && t.column <= column && t.end > column,
  );
  const left = analysis.tokens.find(
    (t) => t.line === line && t.column < column && t.end >= column,
  );
  if (
    (at ?? left)?.role === "comment" ||
    at?.role === "string" ||
    (left?.text.startsWith('"') && left.role === "invalid")
  )
    return analysis;
  const tokens = analysis.tokens.filter((t) => t.role !== "comment");
  const number = statement(tokens, cursor, source);
  const current = tokens.filter((t) => t.statement === number);
  const prior = tokens.filter((t) => t.statement < number);
  const hover = at && help(at, current, prior, index);
  const before = current.filter(
    (t) => t.line < line || (t.line === line && t.column < column),
  );
  let from = column;
  let to = column;
  let prefix = "";
  const word = at?.column === column && at.role !== "symbol" ? at : left;
  if (word && ["name", "keyword", "command", "option"].includes(word.role)) {
    from = word.column;
    to = word.end;
    prefix = word.text.slice(0, column - from);
    if (from < column) before.pop();
  } else if (left && (left.role === "length" || left.role === "invalid")) {
    const unit = left.text.match(/[a-z]+$/)?.[0];
    if (
      unit &&
      left.end - unit.length > left.column &&
      column >= left.end - unit.length
    ) {
      from = left.end - unit.length;
      to = left.end;
      prefix = unit.slice(0, column - from);
      before.pop();
    }
  }
  // Keep later options in scope, but let the user replace the current key.
  const lineForCompletion =
    word?.role === "option" ? current.filter((t) => t !== word) : current;
  const options = candidates(
    before,
    lineForCompletion,
    prior,
    index,
    kind === "figf",
  );
  return {
    ...analysis,
    hover,
    completion: {
      from,
      to,
      items: options.filter((item) => item.label.startsWith(prefix)),
    },
  };
}
