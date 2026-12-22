import type { ReadonlySignal } from "@preact/signals";

export function App({ status }: { status: ReadonlySignal<string> }) {
  return <span role="status">{status.value}</span>;
}
