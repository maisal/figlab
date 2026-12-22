import { signal } from "@preact/signals";
import { render } from "preact";
import { App } from "./app";
import { statusMessage } from "./status";

const app = document.querySelector<HTMLElement>("#app");
if (app) {
  const status = signal(statusMessage());
  render(<App status={status} />, app);
}
