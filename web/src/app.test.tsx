// @vitest-environment happy-dom
import { signal } from "@preact/signals";
import { render } from "preact";
import { act } from "preact/test-utils";
import { expect, it } from "vitest";
import { App } from "./app";
import { statusMessage } from "./status";

it("renders the current status and follows changes to the signal", async () => {
  const root = document.createElement("main");
  const status = signal(statusMessage());
  render(<App status={status} />, root);
  expect(root.textContent).toBe("figlab is under construction.");

  await act(() => {
    status.value = "Reading data.csv";
  });
  expect(root.textContent).toBe("Reading data.csv");
  render(null, root);
});
