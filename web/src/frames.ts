import type { Bounds } from "./navigation";
import type { View } from "./bridge";

export type Frame = View & { width: number };
type Draw = (
  frame: Frame,
  paint: (data: DataView, effective: Bounds) => void,
) => Promise<void>;

// Keep one request in flight and only the newest waiting frame. A pan can
// still use an earlier image. A change to the visible lines invalidates it.
export function frames(
  draw: Draw,
  paint: (data: DataView, effective: Bounds, requested: Bounds | null) => void,
  failed: (reason: unknown) => void,
) {
  let pending: Frame | undefined;
  let active = true;
  let running = false;
  let visible: View["hidden"];
  function report(reason: unknown) {
    if (active && !pending) failed(reason);
  }
  async function flush() {
    if (running) return;
    running = true;
    while (active && pending) {
      const next = pending;
      pending = undefined;
      try {
        await draw(next, (data, effective) => {
          if (active && visible === next.hidden)
            paint(data, effective, next.bounds);
        });
      } catch (reason) {
        report(reason);
      }
    }
    running = false;
  }
  return {
    request(frame: Frame) {
      if (!active) return;
      visible = frame.hidden;
      pending = frame;
      void flush();
    },
    dispose() {
      active = false;
      pending = undefined;
    },
  };
}
