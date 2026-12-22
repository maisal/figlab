// @vitest-environment happy-dom
import { render } from "preact";
import { act } from "preact/test-utils";
import { expect, it, vi } from "vitest";
import { version } from "../../package.json";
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
  finish({
    open,
    cells: vi.fn(),
    inspect: vi.fn(),
    hover: vi.fn(),
    fit: vi.fn(),
    select: vi.fn(),
    dispose,
    draw: vi.fn(),
    applyView: vi.fn(),
    svg: vi.fn(),
  });
  await connecting;
  expect(dispose).toHaveBeenCalledOnce();
  expect(open).not.toHaveBeenCalled();
});

it("shows a rejected file and allows another selection", async () => {
  const root = document.createElement("main");
  const open = vi
    .fn()
    .mockRejectedValueOnce(new Error("Bad header"))
    .mockRejectedValueOnce(new Error("Missing column"))
    .mockRejectedValueOnce(new Error("Over budget"));
  const dispose = vi.fn();
  const connect = vi.fn().mockResolvedValue({ open, dispose });
  render(<App connect={connect} />, root);
  expect(root.textContent).toContain("Choose file");
  expect(connect).not.toHaveBeenCalled();

  for (const message of ["Bad header", "Missing column", "Over budget"]) {
    const file = new File(["x"], "bad.csv");
    const oversized = message === "Over budget";
    if (oversized) Object.defineProperty(file, "size", { value: 500_000_001 });
    const input = root.querySelector("input");
    if (!input) throw new Error("Missing CSV picker");
    Object.defineProperty(input, "files", {
      configurable: true,
      value: [file],
    });
    await act(async () => {
      input.dispatchEvent(new Event("change", { bubbles: true }));
      await Promise.resolve();
    });
    expect(root.textContent).toContain(message);
    expect(root.textContent.includes("Edit settings for bad.csv")).toBe(
      !oversized,
    );
    const choose = [...root.querySelectorAll("button")].find(
      (button) => button.textContent === "Choose file",
    );
    expect(choose?.disabled).toBe(false);
  }
  expect(connect).toHaveBeenCalledTimes(1);
  expect(open).toHaveBeenCalledTimes(3);
  render(null, root);
  expect(dispose).toHaveBeenCalledOnce();
});

it("shows the app version and a project-relative notices link in About", () => {
  const root = document.createElement("main");
  document.body.append(root);
  try {
    render(<App />, root);
    const dialog = root.querySelector("dialog");
    const button = root.querySelector<HTMLButtonElement>(
      'button[aria-haspopup="dialog"]',
    );
    expect(button?.textContent).toBe("About");
    expect(dialog?.open).toBe(false);
    button?.click();
    expect(dialog?.open).toBe(true);
    expect(dialog?.getAttribute("aria-labelledby")).toBe("about-title");
    expect(dialog?.querySelector("#about-title")?.textContent).toBe(
      "About figlab",
    );
    expect(dialog?.textContent).toContain(`Version ${version}`);
    const link = dialog?.querySelector("a");
    expect(link?.textContent).toBe("Third-party notices");
    expect(link?.getAttribute("href")).toBe("./THIRD-PARTY-NOTICES.html");
    expect(link?.target).toBe("_blank");
    dialog?.close();
    expect(dialog?.open).toBe(false);
  } finally {
    render(null, root);
    root.remove();
  }
});
