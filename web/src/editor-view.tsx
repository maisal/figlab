import { render } from "preact";
import { StateEffect, StateField, type Text } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  hoverTooltip,
  keymap,
  lineNumbers,
  placeholder,
} from "@codemirror/view";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { setDiagnostics } from "@codemirror/lint";
import {
  acceptCompletion,
  autocompletion,
  completionKeymap,
  closeCompletion,
  type CompletionSource,
} from "@codemirror/autocomplete";
import { SuggestionDetails } from "./reference";
import { createLanguageBridge } from "./language-bridge";
import type {
  Analysis,
  NameIndex,
  Position,
  Suggestion,
} from "./language-messages";

export function position(doc: Text, at: number): Position {
  const line = doc.lineAt(at);
  const prefix = doc.sliceString(line.from, at);
  return {
    line: line.number,
    column:
      1 + Array.from(line.from ? prefix : prefix.replace(/^\ufeff/, "")).length,
  };
}

// The lexer counts Unicode characters. CodeMirror uses UTF-16 offsets.
// A single forward pass also handles long, token-dense array literals.
export function offsets(doc: Text) {
  let line = 0;
  let column = 1;
  let start = 0;
  let text = "";
  let i = 0;
  return (at: Position) => {
    if (at.line !== line || at.column < column) {
      line = at.line;
      const row = doc.line(line);
      start = row.from;
      text = row.text;
      i = !start && text.startsWith("\ufeff") ? 1 : 0;
      column = 1;
    }
    while (column < at.column && i < text.length) {
      i += (text.codePointAt(i) ?? 0) > 65535 ? 2 : 1;
      column++;
    }
    return start + i;
  };
}

const highlight = StateEffect.define<DecorationSet>();
const colors = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(previous, tr) {
    for (const effect of tr.effects)
      if (effect.is(highlight)) return effect.value;
    return tr.docChanged ? Decoration.none : previous;
  },
  provide: (field) => EditorView.decorations.from(field),
});

function decorate(view: EditorView, { tokens, diagnostics }: Analysis) {
  const { state } = view;
  const offset = offsets(state.doc);
  const marks = Decoration.set(
    tokens.map((token) => {
      const from = offset(token);
      return Decoration.mark({ class: "token-" + token.role }).range(
        from,
        from + token.text.length,
      );
    }),
  );
  const problems = diagnostics.map((d) => ({
    from: offset(d),
    to: offset({ ...d, column: d.column + 1 }),
    severity: "error" as const,
    message: d.code + ": " + d.message,
  }));
  view.dispatch(setDiagnostics(state, problems), {
    effects: highlight.of(marks),
  });
}

function details(suggestion: Suggestion) {
  const dom = document.createElement("div");
  dom.className = "command-help topic-browser";
  const { entry } = suggestion;
  render(
    <article class="topic-content">
      {entry && entry.kind !== "function" ? (
        <>
          <strong>{entry.path}</strong> · {entry.kind}
          {entry.kind === "array" &&
            " · " + entry.type + " [" + entry.shape.join(", ") + "]"}
          {entry.kind === "variable" && " · " + entry.type}
        </>
      ) : (
        <SuggestionDetails suggestion={suggestion} />
      )}
    </article>,
    dom,
  );
  return {
    dom,
    destroy() {
      render(null, dom);
    },
  };
}

function signature({ topic, entry, kind }: Suggestion) {
  if (entry?.kind === "function")
    return "(" + [...entry.inputs, ...entry.params].join(", ") + ")";
  if (topic?.kind === "function")
    return "(" + (topic.args ?? []).map((a) => a.name).join(", ") + ")";
  return kind;
}

export function newline(view: EditorView, continuation = false) {
  const { state } = view;
  const { from } = state.selection.main;
  const row = state.doc.lineAt(from);
  const before = state.sliceDoc(row.from, from);
  const indent = /^ */.exec(before)?.[0] ?? "";
  const extra =
    /^ *for\b.*\bdo *(?:\/\/.*)?$/.test(before) ||
    (!indent && (continuation || /[=([,+*/-] *$/.test(before)));
  view.dispatch(state.replaceSelection("\n" + indent + (extra ? "    " : "")), {
    scrollIntoView: true,
  });
  return true;
}

type Hooks = {
  edit: (source: string) => void;
  problems: (errors: Analysis["diagnostics"]) => void;
  fail: (error: unknown) => void;
  enter: () => void;
  run: () => void;
  save: () => void;
  previous: (step: number) => boolean;
};

export function mountEditor(
  parent: HTMLElement,
  name: string,
  initial: string,
  bridge: ReturnType<typeof createLanguageBridge>,
  hooks: Hooks,
) {
  const prompt = !name;
  const kind = name.endsWith(".figf") ? "figf" : "figc";

  let revision = 0;
  const lifetime = new AbortController();
  const disposed = () => lifetime.signal.aborted;
  let executing = false;
  const query = async (doc: Text, pos?: number) => {
    if (executing || disposed() || view.state.doc !== doc) return;
    const rev = revision;
    try {
      const analysis = await bridge.inspect({
        kind,
        source: doc.toString(),
        cursor: pos === undefined ? undefined : position(doc, pos),
      });
      if (disposed() || view.state.doc !== doc || revision !== rev) return;
      decorate(view, analysis);
      hooks.problems(analysis.diagnostics);
      return analysis;
    } catch (error) {
      if (
        !disposed() &&
        !(error instanceof DOMException && error.name === "AbortError")
      )
        hooks.fail(error);
    }
  };
  const complete: CompletionSource = async (context) => {
    const { state, pos } = context;
    const reply = await query(state.doc, pos);
    const choices = reply?.completion;
    if (context.aborted || !choices?.items.length) return null;
    const { line } = position(state.doc, pos);
    const offset = offsets(state.doc);
    return {
      from: offset({ line, column: choices.from }),
      to: offset({ line, column: choices.to }),
      filter: false,
      options: choices.items.map((item) => ({
        label: item.label,
        detail: signature(item),
        type: item.kind,
        info:
          item.topic || item.entry || item.field
            ? () => details(item)
            : undefined,
      })),
    };
  };
  const view: EditorView = new EditorView({
    parent,
    doc: initial,
    extensions: [
      colors,
      history(),
      prompt ? placeholder("Type a command or expression") : lineNumbers(),
      EditorView.contentAttributes.of({
        "aria-label": name || "Command line",
        spellcheck: "false",
      }),
      EditorView.updateListener.of((update) => {
        if (!update.docChanged) return;
        hooks.edit(update.state.doc.toString());
        void query(update.state.doc);
      }),
      hoverTooltip(
        async (v, pos, side) => {
          const doc = v.state.doc;
          if (side < 0 && pos) pos--;
          const reply = await query(doc, pos);
          const suggestion = reply?.hover;
          if (
            !suggestion ||
            !(suggestion.topic || suggestion.entry || suggestion.field)
          )
            return null;
          const at = position(doc, pos);
          const token = reply.tokens.find(
            (t) =>
              t.line === at.line && t.column <= at.column && t.end > at.column,
          );
          if (!token) return null;
          const from = offsets(doc)(token);
          return {
            pos: from,
            end: from + token.text.length,
            create: () => details(suggestion),
          };
        },
        { hideOnChange: true },
      ),
      autocompletion({
        override: [complete],
        defaultKeymap: false,
        interactionDelay: 0,
      }),
      keymap.of([
        {
          key: "Mod-s",
          run: () => {
            if (prompt) return false;
            hooks.save();
            return true;
          },
        },
        {
          key: "Mod-Enter",
          run: () => {
            hooks.run();
            return true;
          },
        },
        { key: "Shift-Enter", run: (v) => newline(v, prompt) },
        {
          key: "Enter",
          run: (v) => {
            closeCompletion(v);
            if (!prompt) return newline(v);
            hooks.enter();
            return true;
          },
        },
        { key: "Tab", run: acceptCompletion },
        ...completionKeymap.filter((k) => k.key !== "Enter"),
        { key: "ArrowUp", run: () => prompt && hooks.previous(-1) },
        { key: "ArrowDown", run: () => prompt && hooks.previous(1) },
        ...historyKeymap,
        ...defaultKeymap,
      ]),
    ],
  });
  return {
    view,
    index(version: number, index: NameIndex) {
      revision = version;
      bridge.replaceIndex(version, index);
      closeCompletion(view);
      void query(view.state.doc);
    },
    // Keep typing responsive while commands execute on the compute side.
    // Only the brief split into statements owns the language query.
    async analyze(source: string) {
      executing = true;
      try {
        return await bridge.inspect({ source, kind: "figc" });
      } finally {
        executing = false;
        void query(view.state.doc);
      }
    },
    dispose() {
      lifetime.abort();
      view.destroy();
    },
  };
}
