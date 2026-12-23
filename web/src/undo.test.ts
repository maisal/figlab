import { expect, it } from "vitest";
import { UndoStack, undoBudget } from "./undo";
import { Recording } from "./recording";

it("keeps a failed transition in place, drops redo only on commit", async () => {
  const edits = new UndoStack<number>();
  const token = { id: 1, bytes: 100 };
  edits.push(0, token);
  edits.push(1);
  const fail = () => Promise.reject(new Error("invalid graph"));
  const move = () => Promise.resolve();
  await expect(edits.move("undo", 2, fail)).rejects.toThrow("invalid graph");
  expect(edits.status()).toEqual({ undo: true, redo: false, limited: false });
  expect(await edits.move("undo", 2, move)).toBe(1);
  expect(await edits.move("undo", 1, move)).toBe(0);
  expect(await edits.move("redo", 0, move)).toBe(1);
  expect(await edits.move("undo", 1, move)).toBe(0);
  expect(edits.push(0)).toEqual([1]);
  expect(edits.status().redo).toBe(false);
});

it("retains graph changes after the last discarded data step", async () => {
  const edits = new UndoStack<number>();
  edits.push(0);
  edits.push(1, { id: 1, bytes: undoBudget });
  edits.push(2);
  expect(edits.push(3, { id: 2, bytes: 1 })).toEqual([1]);
  const move = () => Promise.resolve();
  expect(await edits.move("undo", 4, move)).toBe(3);
  expect(await edits.move("undo", 3, move)).toBe(2);
  expect(edits.status()).toEqual({ undo: false, redo: true, limited: true });
  expect(edits.push(2, null)).toEqual([2]);
  expect(edits.status()).toEqual({ undo: false, redo: false, limited: true });
  edits.reset();
  expect(edits.status().limited).toBe(false);
});

it("shares a recording prefix through save, undo and divergence", () => {
  const a = new Recording();
  a.add("array x = [0]");
  const b = a.fork();
  b.reserve(["root.fit1"]);
  b.add("x[0] = 3");
  b.saved();
  expect(b.free("fit")).toBe("root.fit2");
  expect(a.free("fit")).toBe("root.fit1");
  a.add("x[0] = 7");
  expect(a.text()).toBe("array x = [0]\nx[0] = 7\n");
  expect(b.text()).toBe("array x = [0]\nx[0] = 3\n");
});
