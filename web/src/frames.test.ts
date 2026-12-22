import { expect, test } from "vitest";
import { frames, type Frame } from "./frames";

test("rapid gestures use the newest requested range after one late frame", async () => {
  const calls: number[] = [];
  const painted: number[] = [];
  const waits: (() => void)[] = [];
  const view = new DataView(new ArrayBuffer(1));
  const queue = frames(
    async (frame, paint) => {
      calls.push(frame.width);
      await new Promise<void>((resolve) => waits.push(resolve));
      paint(view, [0, 1, 0, 1]);
    },
    (_, __, requested) => painted.push(requested?.[0] ?? 0),
    () => {
      throw new Error("unexpected failure");
    },
  );
  const hidden: string[] = [];
  function move(x: number, off = hidden) {
    const frame: Frame = {
      width: x,
      bounds: [x, x + 1, 0, 1],
      hidden: off,
      logX: false,
      logY: false,
    };
    queue.request(frame);
  }
  async function release() {
    waits.shift()?.();
    await Promise.resolve();
    await Promise.resolve();
  }
  move(1);
  move(2);
  move(3);
  expect(calls).toEqual([1]);
  await release();
  expect(calls).toEqual([1, 3]);
  expect(painted).toEqual([1]);
  move(4, ["a"]);
  await release();
  expect(calls).toEqual([1, 3, 4]);
  expect(painted).toEqual([1]);
  move(5);
  queue.dispose();
  await release();
  expect(calls).toEqual([1, 3, 4]);
  expect(painted).toEqual([1]);
});
