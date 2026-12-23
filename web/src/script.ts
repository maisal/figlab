import type { Analysis, Position, Token } from "./language-messages";

// Use the worker's logical lines. Never send a loop body as a separate
// command, even in a build that can check a loop but cannot execute it.
type Statement = {
  line: number;
  text: string;
  source?: Token;
  syntax?: Analysis["diagnostics"][number];
};
export function statements(text: string, analysis: Analysis): Statement[] {
  const lines = text.split("\n");
  const starts: Token[] = [];
  const ends: number[] = [];
  const sources = new Map<number, Token>();
  let depth = 0;
  let previous = 0;
  for (const token of analysis.tokens) {
    if (!token.statement) continue;
    if (previous === token.statement) {
      const start = starts.at(-1);
      if (
        start?.text === "source" &&
        token.role === "name" &&
        !sources.has(previous)
      )
        sources.set(previous, token);
      ends[starts.length - 1] = token.line;
      continue;
    }
    previous = token.statement;
    if (!depth) starts.push(token);
    ends[starts.length - 1] = token.line;
    if (token.text === "for") depth++;
    if (token.text === "end" && depth) depth--;
  }
  const syntax = analysis.diagnostics.find((d) => /^E[12]/.test(d.code));
  // A tab on a blank or comment line can give an error without a token.
  if (syntax && (!starts[0] || syntax.line < starts[0].line))
    return [{ line: syntax.line, text: "", syntax }];
  const commands = starts.map((token, i) => {
    const next = ends[i] ?? token.line;
    return {
      line: token.line,
      source: sources.get(token.statement),
      text: lines.slice(token.line - 1, next).join("\n"),
      syntax:
        syntax && syntax.line >= token.line && syntax.line <= next
          ? syntax
          : token.text === "source"
            ? analysis.diagnostics.find(
                (d) =>
                  d.line >= token.line &&
                  d.line <= next &&
                  d.code.startsWith("E4"),
              )
            : undefined,
    };
  });
  // A layout error between logical statements must not suppress the
  // valid statement before it.
  if (syntax && !commands.some((command) => command.syntax === syntax)) {
    const before = commands.filter((command) => command.line < syntax.line);
    return [...before, { line: syntax.line, text: "", syntax }];
  }
  return commands;
}

export function incomplete({ tokens, diagnostics }: Analysis) {
  if (diagnostics.some((d) => d.code === "E1010")) return true;
  let open = 0;
  let last: Token | undefined;
  for (const t of tokens) {
    if (!t.statement) continue;
    last = t;
    if (t.text === "(" || t.text === "[") open++;
    if (t.text === ")" || t.text === "]") open--;
  }
  return (
    open > 0 ||
    diagnostics.some(
      (d) =>
        d.code === "E2001" && d.line === last?.line && d.column === last.end,
    )
  );
}

// Only canonical commands start at column one. Keep the complete
// continuation when navigating to a long command in the history.
export function historyCommands(source: string) {
  const commands: string[] = [];
  for (const line of source.split("\n")) {
    if (!line.trim() || line.trimStart().startsWith("//")) continue;
    if (line.startsWith(" ") && commands.length)
      commands[commands.length - 1] = (commands.at(-1) ?? "") + "\n" + line;
    else commands.push(line);
  }
  return commands;
}

/** Translate a worker error from one logical statement to the physical
 * position in a selection. An error inside a procedure has its own file.
 */
export function atSource(
  reason: unknown,
  file: string,
  start: Position,
  statement: number,
) {
  const message = reason instanceof Error ? reason.message : String(reason);
  if (message.startsWith("procedures/")) return message;
  const parts = /^(\d+):(\d+): /.exec(message);
  const line = statement + (parts ? Number(parts[1]) - 1 : 0);
  const column =
    (parts ? Number(parts[2]) : 1) + (line === 1 ? start.column - 1 : 0);
  return (
    (file ? file + ":" : "") +
    String(start.line + line - 1) +
    ":" +
    String(column) +
    ": " +
    message.slice(parts?.[0].length ?? 0)
  );
}
