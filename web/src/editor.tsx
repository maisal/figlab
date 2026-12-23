import { useSignal } from "@preact/signals";
import { useLayoutEffect, useMemo, useRef } from "preact/hooks";
import { createLanguageBridge } from "./language-bridge";
import type { Analysis, FunctionEntry } from "./language-messages";
import type { EditorSnapshot, PlotInfo } from "./messages";
import type { PlotBridge } from "./bridge";
import type { Graph } from "./graph";
import { mountEditor, newline, position } from "./editor-view";
import { atSource, historyCommands, incomplete, statements } from "./script";
import "./editor.css";

type Props = {
  session: PlotBridge;
  visible: boolean;
  disabled: boolean;
  revision: number;
  projectId: number;
  begin: (label: string) => boolean;
  finish: (changed: boolean) => void;
  graph: (graph: Graph | undefined, columns?: PlotInfo["columns"]) => void;
  functions: (entries: FunctionEntry[]) => void;
};

type Tab = { name: string; text: string; saved: string; project?: number };
const prompt = { name: "", text: "", saved: "" };

function download(file: string, content: string, type = "text/plain") {
  const url = URL.createObjectURL(new Blob([content], { type }));
  const a = document.createElement("a");
  a.download = file;
  a.href = url;
  a.click();
  setTimeout(() => {
    URL.revokeObjectURL(url);
  }, 30000);
}

function message(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

export function Editor(props: Props) {
  const { session, visible, revision, projectId, disabled } = props;
  const language = useMemo(() => createLanguageBridge(), []);
  const tabs = useSignal<Tab[]>([{ ...prompt }]);
  const active = useSignal("");
  const tabName = active.value;
  const panel = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const editor = useRef<ReturnType<typeof mountEditor> | null>(null);
  const places = useRef(new Map<string, number>());
  const cursor = useRef<{ index: number; draft: string } | null>(null);
  const snapshot = useSignal<EditorSnapshot | null>(null);
  const loaded = useSignal(-1);
  const sources = useRef(new Map<string, FileSystemDirectoryHandle>()).current;
  const filter = useSignal("");
  const limit = useSignal(50);
  const errors = useSignal<Analysis["diagnostics"]>([]);
  const failure = useSignal("");
  const output = useSignal("");
  const status = useSignal("");
  const routine = tabName.endsWith(".figf");
  const saved = snapshot.value;
  const history = useMemo(() => historyCommands(saved?.history ?? ""), [saved]);
  const query = filter.value.toLowerCase();
  const results = useMemo(
    () =>
      history.filter((text) => text.toLowerCase().includes(query)).reverse(),
    [history, query],
  );
  const ready = !disabled && saved && loaded.value === revision;
  const revisionNumber = useRef(0);
  const lastProject = useRef(projectId);
  const jobs = useRef({ run, save, previous });
  jobs.current = { run, save, previous };

  useLayoutEffect(
    () => () => {
      language.dispose();
    },
    [language],
  );

  // Ignore late snapshots. A request queued behind a fit may return
  // after the app has switched to another project.
  useLayoutEffect(() => {
    if (lastProject.current !== projectId) {
      lastProject.current = projectId;
      sources.clear();
      snapshot.value = null;
      status.value = output.value = failure.value = "";
    }
    if (!visible) return;
    let current = true;
    void session
      .editor()
      .then((data) => {
        if (!current) return;
        // An explicit Project connection supersedes an older prompt grant.
        for (const name of data.connected) sources.delete(name);
        snapshot.value = data;
        loaded.value = revision;
        cursor.current = null;
      })
      .catch((e: unknown) => {
        if (current) failure.value = message(e);
      });
    return () => {
      current = false;
    };
  }, [
    visible,
    session,
    revision,
    projectId,
    sources,
    loaded,
    snapshot,
    status,
    output,
    failure,
  ]);

  // One view at a time uses the shared language worker. Buffers live
  // above the view and survive switching tabs, project changes and hiding.
  useLayoutEffect(() => {
    const parent = panel.current;
    const tab = tabs.peek().find((t) => t.name === tabName);
    if (!parent || !tab || !visible) return;
    errors.value = [];
    const instance = mountEditor(parent, tabName, tab.text, language, {
      edit(text) {
        tab.text = text;
        tabs.value = [...tabs.peek()];
        cursor.current = null;
      },
      previous(step) {
        return jobs.current.previous(step);
      },
      enter() {
        void jobs.current.run("enter");
      },
      run() {
        void jobs.current.run("shortcut");
      },
      save() {
        void jobs.current.save();
      },
      problems(issues) {
        errors.value = issues;
      },
      fail(error) {
        failure.value = message(error);
      },
    });
    editor.current = instance;
    const { view } = instance;
    const locations = places.current;
    const anchor = Math.min(
      locations.get(tabName) ?? view.state.doc.length,
      view.state.doc.length,
    );
    view.dispatch({ selection: { anchor }, scrollIntoView: true });
    view.focus();
    return () => {
      locations.set(tabName, view.state.selection.main.head);
      instance.dispose();
      editor.current = null;
    };
  }, [tabs, tabName, language, visible, errors, failure]);

  useLayoutEffect(() => {
    if (visible && editor.current && saved)
      editor.current.index(++revisionNumber.current, saved.index);
  }, [saved, tabName, visible]);

  function replace(text: string) {
    const view = editor.current?.view;
    if (!view) return;
    view.dispatch({
      changes: { from: 0, to: view.state.doc.length, insert: text },
      selection: { anchor: text.length },
      scrollIntoView: true,
    });
    view.focus();
  }

  function previous(step: number) {
    const view = editor.current?.view;
    if (!view || !history.length) return false;
    const { index, draft } = cursor.current ?? {
      index: history.length,
      draft: view.state.doc.toString(),
    };
    const next = index + step;
    if (next < 0 || next > history.length) return false;
    replace(history[next] ?? draft);
    cursor.current = { index: next, draft };
    return true;
  }

  async function run(
    mode: "enter" | "shortcut" | "selection" | "all" | "history",
    replay?: string,
  ) {
    const instance = editor.current;
    if (!instance || !saved || !ready) return;
    if (routine && replay === undefined) return save();
    const { view } = instance;
    const { state } = view;
    const range = state.selection.main;
    const selected =
      mode === "selection" || (mode === "shortcut" && !range.empty);
    if (selected && range.empty) {
      failure.value = "Select a range of commands first.";
      return;
    }
    const start = position(state.doc, selected ? range.from : 0);
    const text =
      replay ??
      (selected ? state.sliceDoc(range.from, range.to) : state.doc.toString());
    if (!text.trim() || !props.begin("Running commands…")) return;
    status.value = output.value = failure.value = "";
    const log: string[] = [];
    let count = 0;
    let line = 1;
    let graph: Graph | undefined;
    let columns: PlotInfo["columns"] | undefined;
    let warning: string | undefined;
    let changed = false;
    const filename = replay === undefined ? tabName : "history.figc";
    try {
      const analysis = await instance.analyze(text);
      if (mode === "enter" && incomplete(analysis)) {
        if (view.state.doc === state.doc) newline(view, true);
        return;
      }
      for (const command of statements(text, analysis)) {
        line = command.line;
        if (command.syntax) {
          const d = command.syntax;
          line = d.line;
          throw new Error(
            "1:" + String(d.column) + ": " + d.code + ": " + d.message,
          );
        }
        const source = command.source;
        let grant: FileSystemDirectoryHandle | undefined;
        if (
          source &&
          !saved.connected.includes(source.text) &&
          !sources.has(source.text)
        ) {
          try {
            const picker = (
              window as Window & {
                showDirectoryPicker?: () => Promise<FileSystemDirectoryHandle>;
              }
            ).showDirectoryPicker;
            if (!picker)
              throw new Error("Choose a source folder in Chrome or Edge.");
            grant = await picker.call(window);
          } catch (error) {
            line = source.line;
            throw new Error(
              "1:" +
                String(source.column) +
                ": E5007: cannot read or write '" +
                source.text +
                "': " +
                message(error),
              { cause: error },
            );
          }
        }
        const result = await session
          .runCommand(
            command.text,
            source && grant
              ? new Map(sources).set(source.text, grant)
              : sources,
          )
          .catch((error: unknown) => {
            // Graph-owner rejections carry a code but no source position.
            // Prefer the checker's location when it found the same problem.
            const reason = message(error);
            const code = /^E[0-9]{4}:/.exec(reason)?.[0];
            const issue =
              code &&
              analysis.diagnostics.find(
                (d) =>
                  d.code + ":" === code &&
                  d.line >= line &&
                  d.line < line + command.text.split("\n").length,
              );
            if (!issue) throw error;
            throw new Error(
              String(issue.line - line + 1) +
                ":" +
                String(issue.column) +
                ": " +
                reason,
              { cause: error },
            );
          });
        if (source && grant) sources.set(source.text, grant);
        count++;
        if (result.changed) {
          graph = result.graph;
          columns = result.quickColumns ?? columns;
          warning = result.warning;
          changed = true;
        }
        log.push(...result.log);
        if (result.file && result.svg)
          download(result.file, result.svg, "image/svg+xml");
      }
      if (!filename && !selected && view.state.doc === state.doc) replace("");
      status.value =
        count === 1
          ? "Ran one command."
          : "Ran " + String(count) + " commands.";
    } catch (error) {
      failure.value = atSource(error, filename, start, line);
    } finally {
      if (changed) props.graph(graph, columns);
      if (warning) log.push(warning);
      output.value = log.join("\n");
      props.finish(count > 0);
    }
  }

  function add(name: string, text = "", project?: number) {
    if (tabs.peek().some((t) => t.name === name)) {
      failure.value =
        name + " is already open. Close its tab before opening another copy.";
      active.value = name;
      return;
    }
    tabs.value = [...tabs.peek(), { name, text, saved: text, project }];
    failure.value = status.value = "";
    active.value = name;
  }

  function create(extension: string) {
    const base = extension === ".figf" ? "functions" : "script";
    let name = base + extension;
    let id = 1;
    while (
      tabs.peek().some((t) => t.name === name) ||
      (saved && Object.hasOwn(saved.procedures, name))
    )
      name = base + String(++id) + extension;
    add(name);
  }

  async function open(file: File | undefined) {
    if (!file || !props.begin("Opening script…")) return;
    try {
      if (!/\.fig[cf]$/.test(file.name))
        throw new Error("Choose a .figc or .figf file.");
      const bytes = await file.arrayBuffer();
      let text: string;
      try {
        text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
      } catch (error) {
        throw new Error("E1004: The file is not valid UTF-8.", {
          cause: error,
        });
      }
      if (/\r(?!\n)/.test(text)) throw new Error("E1003: Invalid line ending.");
      add(file.name, text.replaceAll("\r\n", "\n"));
    } catch (error) {
      failure.value = message(error);
    } finally {
      props.finish(false);
    }
  }

  async function save() {
    const tab = tabs.peek().find((t) => t.name === tabName);
    if (!tab?.name || !ready) return;
    const { name, text } = tab;
    if (!routine) {
      download(name, text);
      tab.saved = text;
      tabs.value = [...tabs.peek()];
      return;
    }
    if (
      tab.project !== projectId &&
      Object.hasOwn(saved.procedures, name) &&
      !window.confirm("Replace " + name + " in the current project?")
    )
      return;
    if (!props.begin("Checking functions…")) return;
    status.value = output.value = failure.value = "";
    let accepted = false;
    try {
      const inputs = { ...saved.procedures, [name]: text };
      const entries = await session.replaceFunctions(
        Object.entries(inputs).map(
          ([path, source]) => new File([source], path),
        ),
      );
      accepted = true;
      tab.project = projectId;
      tab.saved = text;
      tabs.value = [...tabs.peek()];
      props.functions(entries);
      status.value =
        "Functions active. Save the project to keep changes on disk.";
    } catch (error) {
      failure.value = message(error);
    } finally {
      props.finish(accepted);
    }
  }

  return (
    <section class="commands" aria-label="Commands" hidden={!visible}>
      <div class="command-work">
        <div class="command-actions">
          <strong>Commands</strong>
          <button
            class="secondary"
            disabled={disabled}
            onClick={() => {
              create(".figc");
            }}
          >
            New script
          </button>
          <button
            class="secondary"
            disabled={disabled}
            onClick={() => {
              create(".figf");
            }}
          >
            New functions
          </button>
          <input
            ref={input}
            aria-label="Open script or function file"
            type="file"
            accept=".figc,.figf"
            hidden
            onChange={(e) => {
              void open(e.currentTarget.files?.[0]);
              e.currentTarget.value = "";
            }}
          />
          <button
            class="secondary"
            disabled={disabled}
            onClick={() => input.current?.click()}
          >
            Open .figc or .figf
          </button>
          {saved && Object.keys(saved.procedures).length > 0 && (
            <select
              aria-label="Project functions"
              value=""
              disabled={!ready}
              onChange={(e) => {
                const name = e.currentTarget.value;
                add(name, saved.procedures[name], projectId);
                e.currentTarget.value = "";
              }}
            >
              <option value="" disabled>
                Project functions
              </option>
              {Object.keys(saved.procedures).map((name) => (
                <option key={name}>{name}</option>
              ))}
            </select>
          )}
        </div>
        <div class="command-tabs" role="tablist" aria-label="Open commands">
          {tabs.value.map((tab) => (
            <button
              role="tab"
              aria-selected={tab.name === tabName}
              disabled={disabled}
              key={tab.name}
              onClick={() => {
                active.value = tab.name;
              }}
            >
              {tab.name || "Command line"}
              {tab.name && tab.saved !== tab.text ? " •" : ""}
            </button>
          ))}
        </div>
        <div
          ref={panel}
          class={tabName ? "command-editor" : "command-prompt"}
        />
        {errors.value.length > 0 && (
          <div class="command-errors">
            <strong>
              {status.value.startsWith("Ran ")
                ? "Before running again"
                : "Live checks"}{" "}
              · current project
            </strong>
            {errors.value.map((d) => (
              <p class="error">
                {d.line}:{d.column} {d.code} · {d.message}
              </p>
            ))}
          </div>
        )}
        <div class="command-actions">
          {!routine && (
            <button disabled={!ready} onClick={() => void run("all")}>
              {tabName ? "Run script" : "Run"}
            </button>
          )}
          {!!tabName && !routine && (
            <button
              class="secondary"
              disabled={!ready}
              onClick={() => void run("selection")}
            >
              Run selection
            </button>
          )}
          {!!tabName && (
            <button
              class={routine ? "" : "secondary"}
              disabled={!ready}
              onClick={() => void save()}
            >
              {routine ? "Save functions" : "Download script"}
            </button>
          )}
          {routine && (
            <button
              class="secondary"
              onClick={() => {
                download(
                  tabName,
                  editor.current?.view.state.doc.toString() ?? "",
                );
              }}
            >
              Download .figf
            </button>
          )}
          {!!tabName && (
            <button
              class="secondary"
              disabled={disabled}
              onClick={() => {
                const tab = tabs.peek().find((t) => t.name === tabName);
                if (
                  tab &&
                  tab.saved !== tab.text &&
                  !window.confirm(
                    "Discard unsaved changes to " + tab.name + "?",
                  )
                )
                  return;
                tabs.value = tabs.peek().filter((t) => t.name !== tabName);
                places.current.delete(tabName);
                active.value = "";
              }}
            >
              Close tab
            </button>
          )}
          <small>
            {tabName
              ? "Ctrl or ⌘ + Enter to run or save"
              : "Enter to run · Shift+Enter to continue · ↑ ↓ history"}{" "}
            · Ctrl+Space for suggestions · Tab to accept
          </small>
        </div>
        <div aria-live="polite">
          {output.value && <pre class="command-output">{output.value}</pre>}
          {failure.value ? (
            <p class="error">{failure.value}</p>
          ) : (
            <p>{status.value}</p>
          )}
        </div>
      </div>
      <aside>
        <label>
          History
          <input
            type="search"
            aria-label="Search history"
            value={filter.value}
            onInput={(e) => {
              filter.value = e.currentTarget.value;
              limit.value = 50;
            }}
          />
        </label>
        <ul>
          {!results.length && (
            <li>{filter.value ? "No matches" : "No commands yet"}</li>
          )}
          {results.slice(0, limit.value).map((text) => (
            <li>
              <button
                class="recall"
                disabled={disabled}
                title="Edit on command line"
                onClick={() => {
                  if (tabName) {
                    const prompt = tabs.peek()[0];
                    if (prompt) prompt.text = text;
                    places.current.delete("");
                    active.value = "";
                  } else replace(text);
                }}
              >
                {text}
              </button>
              <button
                class="secondary"
                disabled={!ready}
                onClick={() => void run("history", text)}
              >
                Rerun
              </button>
            </li>
          ))}
          {results.length > limit.value && (
            <li>
              <button
                class="secondary"
                onClick={() => {
                  limit.value += 50;
                }}
              >
                Show older
              </button>
            </li>
          )}
        </ul>
      </aside>
    </section>
  );
}
