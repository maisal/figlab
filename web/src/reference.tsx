import { render } from "preact";
import { useCallback, useLayoutEffect, useRef, useState } from "preact/hooks";
import {
  colors,
  defaultText,
  fieldType,
  findTopics,
  topics,
  type Field,
  type Topic,
} from "./catalog";
import "./reference.css";

const groups = [
  ["command", "Commands"],
  ["function", "Functions"],
  ["model", "Fit models"],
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

// Typeset the simple powers and numbered parameters in the built-in models.
// The exact command-language expression is always available just below it.
function Formula({ body }: { body: string }) {
  const parts = body.match(/\^(?:\d+|[a-zA-Z]+)|[a-zA-Z]+\d*|./gu) ?? [];
  return (
    <div class="formula" aria-hidden="true">
      {parts.map((part, i) => {
        if (part.startsWith("^")) return <sup key={i}>{part.slice(1)}</sup>;
        if (part === "*") return " · ";
        if (part === "-") return "−";
        const pair = /^([a-zA-Z]+)(\d*)$/.exec(part);
        if (!pair || ["exp", "ln", "sin", "voigtpeak"].includes(part))
          return part;
        return (
          <span key={i}>
            <i>{pair[1]}</i>
            {pair[2] && <sub>{pair[2]}</sub>}
          </span>
        );
      })}
    </div>
  );
}

export function Details({ topic }: { topic: Topic }) {
  const {
    name,
    kind,
    doc,
    args,
    options,
    creates,
    returns,
    examples,
    body,
    params,
    guess,
    derived,
  } = topic;
  return (
    <>
      <p class="kind">{kind === "model" ? "Fit model" : kind}</p>
      <h1>{name}</h1>
      <p class="intro">{doc}</p>
      {body && (
        <section>
          <h2>Formula</h2>
          <Formula body={body} />
          <pre>{body}</pre>
        </section>
      )}
      {!!examples?.length && (
        <section>
          <h2>{examples.length === 1 ? "Example" : "Examples"}</h2>
          <pre>{examples.join("\n")}</pre>
        </section>
      )}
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
      {params && (
        <section>
          <h2>Parameters</h2>
          <dl>
            {params.map((p) => (
              <div key={p.name}>
                <dt>
                  <code>{p.name}</code>
                  {p.unit && <small>Unit {p.unit}</small>}
                </dt>
                <dd>
                  {p.doc} {p.constraint && <code>{p.constraint}</code>}
                </dd>
              </div>
            ))}
          </dl>
        </section>
      )}
      {guess && (
        <section>
          <h2>Initial estimates</h2>
          <p>{guess}</p>
        </section>
      )}
      {!!derived?.length && (
        <section>
          <h2>Derived quantities</h2>
          <dl>
            {derived.map((d) => (
              <div key={d.name}>
                <dt>
                  <code>{d.name}</code>
                  {d.unit && <small>Unit {d.unit}</small>}
                </dt>
                <dd>
                  {d.doc}
                  <pre>{d.expr}</pre>
                </dd>
              </div>
            ))}
          </dl>
        </section>
      )}
    </>
  );
}

function currentName() {
  return location.hash.slice(1) || "load";
}

function Reference() {
  const [name, setName] = useState(currentName);
  const [query, setQuery] = useState("");
  const content = useRef<HTMLElement>(null);
  const topic = topics.find((t) => t.name === name);
  const matches = findTopics(query);
  const best =
    matches.find((t) => t.name === query.toLowerCase().trim()) ?? matches[0];

  const follow = useCallback(() => {
    setName(currentName());
    setQuery("");
    content.current?.focus({ preventScroll: true });
    window.scrollTo(0, 0);
  }, []);
  useLayoutEffect(() => {
    window.addEventListener("hashchange", follow);
    return () => {
      window.removeEventListener("hashchange", follow);
    };
  }, [follow]);
  useLayoutEffect(() => {
    document.title = (topic?.name ?? "Unknown topic") + " · figlab reference";
    if (query) return;
    const nav = document.querySelector("nav");
    const current = nav?.querySelector("[aria-current]");
    if (!nav || !current) return;
    // Scroll the topic list without moving the page header off screen.
    const list = nav.getBoundingClientRect();
    const item = current.getBoundingClientRect();
    if (item.top < list.top || item.bottom > list.bottom) {
      nav.scrollTop += item.top - list.top - (list.height - item.height) / 2;
    }
  }, [topic, query]);

  return (
    <>
      <aside>
        <label htmlFor="query">Find a topic</label>
        <input
          id="query"
          type="search"
          placeholder="Search names or descriptions"
          value={query}
          onInput={(e) => {
            setQuery(e.currentTarget.value);
          }}
          onKeyDown={(e) => {
            if (!e.isComposing && e.key === "Enter" && best) {
              e.preventDefault();
              if (location.hash === "#" + best.name) follow();
              else location.hash = best.name;
            }
            if (e.key === "Escape") setQuery("");
          }}
        />
        <nav aria-label="Topics">
          {!matches.length && <p role="status">No topics found.</p>}
          {groups.map(([kind, title]) => {
            const items = matches.filter((item) => item.kind === kind);
            return items.length ? (
              <section key={kind}>
                <h2>
                  {title} <span>{items.length}</span>
                </h2>
                {items.map((item) => (
                  <a
                    key={item.name}
                    href={"#" + item.name}
                    onClick={(event) => {
                      if (
                        event.button === 0 &&
                        !event.metaKey &&
                        !event.ctrlKey &&
                        !event.altKey &&
                        !event.shiftKey &&
                        location.hash === "#" + item.name
                      ) {
                        event.preventDefault();
                        follow();
                      }
                    }}
                    aria-current={item === topic ? "page" : undefined}
                  >
                    {item.name}
                  </a>
                ))}
              </section>
            ) : null;
          })}
        </nav>
      </aside>
      <main ref={content} tabIndex={-1}>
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
      </main>
    </>
  );
}

const root = document.getElementById("reference");
if (root) render(<Reference />, root);
