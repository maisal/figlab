// @vitest-environment happy-dom
import { render } from "preact";
import { expect, it } from "vitest";
import { findTopics, topics, fieldType, defaultText } from "./catalog";
import { Details } from "./reference";
import { colors } from "../../spec/commands.json";

it("renders every topic from the catalog with its examples, arguments and outputs", () => {
  const container = document.createElement("main");
  for (const topic of topics) {
    render(<Details topic={topic} />, container);
    expect(container.querySelector("h1")?.textContent).toBe(topic.name);
    const text = container.textContent;
    expect(text).toContain(topic.doc);
    for (const example of topic.examples ?? []) expect(text).toContain(example);
    for (const f of [...(topic.args ?? []), ...(topic.options ?? [])]) {
      expect(text).toContain(f.name);
      expect(text).toContain(f.doc);
      expect(text).toContain(fieldType(f));
      if (f.default !== undefined)
        expect(text).toContain("Default " + defaultText(f));
      for (const v of f.values ?? []) expect(text).toContain(v);
    }
    if (topic.returns) expect(text).toContain(topic.returns.doc);
    for (const creation of topic.creates ?? []) {
      expect(text).toContain(creation.doc);
      for (const item of creation.contents ?? [])
        expect(text).toContain(item.name);
    }
    if (topic.body) expect(text).toContain(topic.body);
    if (topic.guess) expect(text).toContain(topic.guess);
    for (const p of topic.params ?? []) {
      expect(text).toContain(p.doc);
      if (p.constraint) expect(text).toContain(p.constraint);
    }
    for (const d of topic.derived ?? []) expect(text).toContain(d.expr);
  }
  render(null, container);
});
it("shows the record value types and palette from the command table", () => {
  const container = document.createElement("main");
  const selected = topics.filter((t) =>
    ["fit", "plot", "style"].includes(t.name),
  );
  expect(selected).toHaveLength(3);
  for (const topic of selected) {
    render(<Details topic={topic} />, container);
    if (topic.name === "fit") {
      expect(container.textContent).toContain("record of number");
      expect(container.textContent).toContain("record of range");
    } else {
      for (const [name, hex] of Object.entries(colors)) {
        expect(container.textContent).toContain(name + " " + hex);
      }
      expect(container.textContent).toContain("#rrggbbaa");
    }
  }
  render(null, container);
});
it("searches names, descriptions and option names without changing source order", () => {
  expect(findTopics("  ")).toEqual(topics);
  for (const [term, expected] of [
    [" GaUsS ", "gauss"],
    ["exponential", "exp"],
    ["encoding", "load"],
  ] as const)
    expect(findTopics(term).some((t) => t.name === expected)).toBe(true);
  expect(findTopics("not-a-topic")).toEqual([]);
});
