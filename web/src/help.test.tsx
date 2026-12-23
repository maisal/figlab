// @vitest-environment happy-dom
import { render } from "preact";
import { act } from "preact/test-utils";
import { afterEach, expect, it, vi } from "vitest";
import { topics } from "./catalog";
import { HelpButton } from "./help";
import { inspect } from "./language";
import type { FunctionEntry } from "./language-messages";
import { Details, Reference, SuggestionDetails } from "./reference";

const root = document.createElement("div");
const popup = document.createElement("div");
afterEach(() => {
  render(null, root);
  render(null, popup);
});

const custom: FunctionEntry = {
  kind: "function",
  path: "Custom",
  inputs: ["x"],
  params: ["alpha", "beta"],
  help: "fn Custom(x | alpha, beta)\nLinear transform <b>α</b>\n  alpha  gain\n",
};

function suggestions(name: string) {
  const { hover, completion } = inspect(
    {
      diagnostics: [],
      tokens: [
        {
          line: 1,
          column: 1,
          end: 5,
          statement: 1,
          role: "command",
          text: "help",
        },
        {
          line: 1,
          column: 6,
          end: 6 + name.length,
          statement: 1,
          role: "name",
          text: name,
        },
      ],
    },
    { kind: "figc", source: "help " + name, cursor: { line: 1, column: 6 } },
    { folder: "root", entries: [custom] },
  );
  const item = completion?.items.find((item) => item.label === name);
  if (!hover || !item) throw new Error("Missing help for " + name);
  return [hover, item];
}

it("shows the reference entry for each hover and completion", () => {
  for (const topic of topics) {
    render(<Details topic={topic} />, root);
    for (const suggestion of suggestions(topic.name)) {
      render(<SuggestionDetails suggestion={suggestion} />, popup);
      expect(popup.innerHTML).toBe(root.innerHTML);
    }
  }
});

it("distinguishes a positional value from a named option in worker details", () => {
  const topic = topics.find((t) => t.name === "axis");
  const position = topic?.args?.find((a) => a.name === "position");
  const scale = topic?.options?.find((o) => o.name === "scale");
  if (!position || !scale) throw new Error("Missing axis fields");
  render(
    <SuggestionDetails
      suggestion={{ label: "left", kind: "value", topic, field: position }}
    />,
    popup,
  );
  expect(popup.querySelector("dt code")?.textContent).toBe("position");
  expect(popup.textContent).toContain(position.doc);
  render(
    <SuggestionDetails
      suggestion={{ label: "scale", kind: "option", field: scale }}
    />,
    popup,
  );
  expect(popup.querySelector("dt code")?.textContent).toBe("scale=");
  expect(popup.textContent).toContain(scale.doc);
});

it("searches loaded comments and shows the same plain text in Help and the editor", async () => {
  const { href } = location;
  const { title } = document;
  render(<HelpButton functions={[custom]} />, root);
  await act(async () => {
    root.querySelector("button")?.click();
    await vi.dynamicImportSettled();
  });
  const search = root.querySelector("input");
  if (!search) throw new Error("Missing topic search");
  await act(() => {
    search.value = "linear transform";
    search.dispatchEvent(new Event("input"));
  });
  expect(root.querySelector("nav button")?.textContent).toBe(custom.path);
  expect(root.querySelector("nav a")).toBeNull();
  await act(() => {
    search.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter" }));
  });
  expect(root.querySelector("article h1")?.textContent).toBe(custom.path);
  expect(root.querySelector("article pre")?.textContent).toBe(custom.help);
  expect(root.querySelector("article b")).toBeNull();
  expect(location.href).toBe(href);
  expect(document.title).toBe(title);

  for (const suggestion of suggestions(custom.path)) {
    render(<SuggestionDetails suggestion={suggestion} />, popup);
    expect(popup.querySelector("pre")?.textContent).toBe(custom.help);
    expect(popup.querySelector("b")).toBeNull();
  }

  render(<HelpButton functions={[{ ...custom, help: undefined }]} />, root);
  expect(root.querySelector("article pre")?.textContent).toBe(
    "fn Custom(x | alpha, beta)",
  );
  render(<HelpButton functions={[]} />, root);
  expect(root.textContent).not.toContain(custom.path);
  expect(root.querySelector("article h1")?.textContent).toBe("load");
});

it("keeps project entries out of public navigation and links", () => {
  const { title } = document;
  try {
    render(<Reference functions={[custom]} />, root);
    expect(root.querySelectorAll("nav a")).toHaveLength(topics.length);
    expect(root.querySelector("nav button")).toBeNull();
    expect(root.textContent).not.toContain(custom.path);
    expect(root.innerHTML).not.toContain("Linear transform");
  } finally {
    document.title = title;
  }
});
