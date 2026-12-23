import type { FunctionEntry, Suggestion } from "./language-messages";
import { Examples, ModelDetails } from "./model-details";
import {
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "preact/hooks";
import {
  colors,
  defaultText,
  fieldType,
  findTopics,
  functionTopic,
  isModel,
  topics,
  type Field,
  type Topic,
} from "./catalog";
import "./reference.css";

const groups = [
  ["command", "Commands"],
  ["function", "Functions"],
  ["model", "Fit models"],
  ["user function", "User functions"],
] as const;

function Fields({
  fields,
  options = false,
}: {
  fields: Field[];
  options?: boolean;
}) {
  if (!fields.length) return null;
  return (
    <section>
      <h2>{options ? "Options" : "Arguments"}</h2>
      <dl>
        {fields.map((f) => (
          <div key={f.name}>
            <dt>
              <code>
                {f.prefix && f.prefix + " "}
                {f.name}
                {(options || f.named) && "="}
              </code>
              <small>
                {fieldType(f)}
                {(options ? f.required : !f.optional) ? " · required" : ""}
              </small>
            </dt>
            <dd>
              {f.doc}
              {f.type === "color" && (
                <>
                  <p>
                    Use <code>#rrggbb</code>, <code>#rrggbbaa</code> or a name
                    below.
                  </p>
                  <div class="values">
                    {Object.entries(colors).map(([name, hex]) => (
                      <code key={name}>
                        <span class="swatch" style={{ background: hex }} />
                        {name} {hex}
                      </code>
                    ))}
                  </div>
                </>
              )}
              {f.values && (
                <div class="values">
                  {f.values.map((v) => (
                    <code key={v}>{v}</code>
                  ))}
                </div>
              )}
              {f.default !== undefined && (
                <small>
                  Default <code>{defaultText(f)}</code>
                </small>
              )}
              {f.min !== undefined && <small>Minimum {f.min}</small>}
              {f.max !== undefined && <small>Maximum {f.max}</small>}
            </dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

/** Use the topic or option the language worker resolved at the cursor. */
export function SuggestionDetails({ suggestion }: { suggestion: Suggestion }) {
  const { entry, field, topic } = suggestion;
  if (entry?.kind === "function")
    return <Details topic={functionTopic(entry)} />;
  if (field) {
    const argument = topic?.args?.some((arg) => arg.name === field.name);
    return <Fields fields={[field]} options={!argument} />;
  }
  return topic ? <Details topic={topic} /> : null;
}

export function Details({ topic }: { topic: Topic }) {
  const { name, kind, doc, args, options, creates, returns, examples } = topic;
  if (isModel(topic)) {
    return (
      <>
        <p class="kind">Fit model</p>
        <h1>{name}</h1>
        <ModelDetails model={topic} />
      </>
    );
  }
  if (kind === "user function") {
    return (
      <>
        <p class="kind">User function</p>
        <h1>{name}</h1>
        <pre>{doc}</pre>
      </>
    );
  }
  return (
    <>
      <p class="kind">{kind}</p>
      <h1>{name}</h1>
      <p class="intro">{doc}</p>
      <Examples examples={examples} />
      {args && <Fields fields={args} />}
      {options && <Fields fields={options} options />}
      {returns && (
        <section>
          <h2>Returns</h2>
          <p>
            <code>{returns.type}</code> {returns.doc}
          </p>
        </section>
      )}
      {creates && (
        <section>
          <h2>Creates</h2>
          {creates.map((c) => (
            <div key={c.kind}>
              <p>
                <b>{c.kind}</b>{" "}
                {c.name_from?.map((n) => (
                  <code key={n}>{n}</code>
                ))}{" "}
                {c.doc}
              </p>
              {c.contents && (
                <dl>
                  {c.contents.map((item) => (
                    <div key={item.name}>
                      <dt>
                        <code>{item.name}</code>
                        <small>{item.kind}</small>
                      </dt>
                      <dd>{item.doc}</dd>
                    </div>
                  ))}
                </dl>
              )}
            </div>
          ))}
        </section>
      )}
    </>
  );
}

function currentName() {
  return location.hash.slice(1) || "load";
}

// Only the public page owns the document title and fragment. The panel
// keeps its own selection so browsing topics cannot navigate away from a plot.
export function Reference({
  panel = false,
  functions,
}: {
  panel?: boolean;
  functions?: readonly FunctionEntry[];
}) {
  const catalog = useMemo(
    () =>
      panel && functions?.length
        ? [...topics, ...functions.map(functionTopic)]
        : topics,
    [panel, functions],
  );
  const [name, setName] = useState(() => (panel ? "load" : currentName()));
  const [query, setQuery] = useState("");
  const search = useRef<HTMLInputElement>(null);
  const navigation = useRef<HTMLElement>(null);
  const content = useRef<HTMLElement>(null);
  const Content = panel ? "article" : "main";
  const topic =
    catalog.find((t) => t.name === name) ??
    (panel ? topics.find((t) => t.name === "load") : undefined);
  const matches = findTopics(query, catalog);
  const term = query.trim();
  const best =
    matches.find((t) => t.name === term) ??
    matches.find((t) => t.name.toLowerCase() === term.toLowerCase()) ??
    matches[0];

  const follow = useCallback(
    (next: string) => {
      setName(next);
      setQuery("");
      const text = content.current;
      text?.focus({ preventScroll: true });
      if (!panel) window.scrollTo(0, 0);
      else if (text) text.scrollTop = 0;
    },
    [panel],
  );
  useLayoutEffect(() => {
    if (panel) {
      search.current?.focus();
      return;
    }
    const onHash = () => {
      follow(currentName());
    };
    window.addEventListener("hashchange", onHash);
    return () => {
      window.removeEventListener("hashchange", onHash);
    };
  }, [follow, panel]);
  useLayoutEffect(() => {
    if (!panel)
      document.title = (topic?.name ?? "Unknown topic") + " · figlab reference";
    if (query) return;
    const nav = navigation.current;
    const current = nav?.querySelector("[aria-current]");
    if (!nav || !current) return;
    // Scroll the topic list without moving the page header off screen.
    const list = nav.getBoundingClientRect();
    const item = current.getBoundingClientRect();
    if (item.top < list.top || item.bottom > list.bottom) {
      nav.scrollTop += item.top - list.top - (list.height - item.height) / 2;
    }
  }, [panel, topic, query]);

  return (
    <div class="topic-browser">
      <aside>
        <label htmlFor="query">Find a topic</label>
        <input
          ref={search}
          id="query"
          type="search"
          placeholder="Name, option or description"
          value={query}
          onInput={(e) => {
            setQuery(e.currentTarget.value);
          }}
          onKeyDown={(e) => {
            if (e.isComposing) return;
            if (e.key === "Enter" && best) {
              e.preventDefault();
              if (panel || location.hash === "#" + best.name) follow(best.name);
              else location.hash = best.name;
            }
            if (e.key === "Escape" && query) {
              e.preventDefault();
              setQuery("");
            }
          }}
        />
        <nav ref={navigation} aria-label="Topics">
          {!matches.length && <p role="status">No topics found.</p>}
          {groups.map(([kind, title]) => {
            const items = matches.filter((item) => item.kind === kind);
            return items.length ? (
              <section key={kind}>
                <h2>
                  {title} <span>{items.length}</span>
                </h2>
                {items.map((item) =>
                  item.kind === "user function" ? (
                    <button
                      key={item.name}
                      type="button"
                      aria-current={item === topic ? "page" : undefined}
                      onClick={() => {
                        follow(item.name);
                      }}
                    >
                      {item.name}
                    </button>
                  ) : (
                    <a
                      key={item.name}
                      href={(panel ? "./reference.html#" : "#") + item.name}
                      onClick={(event) => {
                        if (
                          event.button === 0 &&
                          !event.metaKey &&
                          !event.ctrlKey &&
                          !event.altKey &&
                          !event.shiftKey &&
                          (panel || location.hash === "#" + item.name)
                        ) {
                          event.preventDefault();
                          follow(item.name);
                        }
                      }}
                      aria-current={item === topic ? "page" : undefined}
                    >
                      {item.name}
                    </a>
                  ),
                )}
              </section>
            ) : null;
          })}
        </nav>
      </aside>
      <Content
        class="topic-content"
        ref={content}
        tabIndex={-1}
        aria-label={topic?.name}
      >
        {topic ? (
          <Details topic={topic} />
        ) : (
          <>
            <h1>Unknown topic</h1>
            <p>
              Choose an entry or open <a href="#load">load</a>.
            </p>
          </>
        )}
        <footer>
          This reference describes the language specification. Some features are
          still in development.
        </footer>
      </Content>
    </div>
  );
}
