import type { Model } from "./catalog";
import { Formula } from "./formula";

export function Examples({ examples }: { examples?: string[] }) {
  if (!examples?.length) return null;
  return (
    <section>
      <h2>{examples.length === 1 ? "Example" : "Examples"}</h2>
      <pre>{examples.join("\n")}</pre>
    </section>
  );
}

/** Use identical model help in Quick Fit, the topic browser and the editor. */
export function ModelDetails({ model }: { model: Model }) {
  const { doc, body, params, guess, derived, examples } = model;
  return (
    <>
      <p class="intro">{doc}</p>
      <section>
        <h2>Formula</h2>
        <Formula body={body} />
        <pre>{body}</pre>
      </section>
      <section>
        <h2>Parameters</h2>
        <p>Units use x for the horizontal data and y for the fitted data.</p>
        <dl>
          {params.map((p) => (
            <div key={p.name}>
              <dt>
                <code>{p.name}</code>
                {p.unit && <small>unit {p.unit}</small>}
              </dt>
              <dd>
                {p.doc} {p.constraint && <code>{p.constraint}</code>}
              </dd>
            </div>
          ))}
        </dl>
      </section>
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
                  {d.unit && <small>unit {d.unit}</small>}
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
      <Examples examples={examples} />
    </>
  );
}
