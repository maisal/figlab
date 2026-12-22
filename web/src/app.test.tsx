// @vitest-environment happy-dom
import { render } from "preact";
import { act } from "preact/test-utils";
import { expect, it, vi } from "vitest";
import { App } from "./app";
import type { PlotBridge } from "./bridge";

it("reports drops while busy and releases a connection made after unmount", async () => {
  const root = document.createElement("main");
  let finish: (session: PlotBridge) => void = () => {
    throw new Error("Connection not started");
  };
  const connecting = new Promise<PlotBridge>((resolve) => {
    finish = resolve;
  });
  const dispose = vi.fn();
  const open = vi.fn();
  await act(() => {
    render(<App connect={() => connecting} />, root);
  });
  const input = root.querySelector("input");
  if (!input) throw new Error("Missing CSV picker");
  Object.defineProperty(input, "files", {
    value: [new File([""], "pending.csv")],
  });
  await act(() => {
    input.dispatchEvent(new Event("change", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
  });
  expect(root.textContent).toContain("drop pending.csv again");
  await act(() => {
    render(null, root);
  });
  finish({ open, dispose, draw: vi.fn(), svg: vi.fn() });
  await connecting;
  expect(dispose).toHaveBeenCalledOnce();
  expect(open).not.toHaveBeenCalled();
});

it("shows a rejected file and allows another selection", async () => {
  const root = document.createElement("main");
  const open = vi
    .fn()
    .mockRejectedValueOnce(new Error("Bad header"))
    .mockRejectedValueOnce(new Error("Missing column"));
  const dispose = vi.fn();
  const connect = vi.fn().mockResolvedValue({ open, dispose });
  render(<App connect={connect} />, root);
  expect(root.textContent).toContain("Choose CSV");
  expect(connect).not.toHaveBeenCalled();

  for (const message of ["Bad header", "Missing column"]) {
    const input = root.querySelector("input");
    if (!input) throw new Error("Missing CSV picker");
    Object.defineProperty(input, "files", {
      configurable: true,
      value: [new File(["x"], "bad.csv")],
    });
    await act(async () => {
      input.dispatchEvent(new Event("change", { bubbles: true }));
      await Promise.resolve();
    });
    expect(root.textContent).toContain(message);
    expect(root.querySelector("button")?.disabled).toBe(false);
  }
  expect(connect).toHaveBeenCalledTimes(1);
  expect(open).toHaveBeenCalledTimes(2);
  render(null, root);
  expect(dispose).toHaveBeenCalledOnce();
});
