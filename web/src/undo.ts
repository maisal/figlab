import type { Checkpoint } from "./messages";

export const undoBudget = 100_000_000;
export type Direction = "undo" | "redo";
type Entry<T> = { state: T; data?: Checkpoint };
export type Availability = { undo: boolean; redo: boolean; limited: boolean };

// The main thread owns the order and the inverse graph operations.
// A data token is meaningful only to the worker that issued it.
export class UndoStack<T> {
  private undo: Entry<T>[] = [];
  private redo: Entry<T>[] = [];
  private limited = false;
  private bytes = 0;

  status(): Availability {
    return {
      undo: !!this.undo.length,
      redo: !!this.redo.length,
      limited: this.limited,
    };
  }

  reset() {
    this.undo = [];
    this.redo = [];
    this.limited = false;
    this.bytes = 0;
  }

  // A recorded read or export creates no inverse, but it starts a
  // different command sequence. Redo must not erase that new recording.
  branch(): number[] {
    const release: number[] = [];
    for (const { data } of this.redo) {
      if (!data) continue;
      this.bytes -= data.bytes;
      release.push(data.id);
    }
    this.redo = [];
    return release;
  }

  // An edit larger than the budget is a barrier. Never skip across a
  // missing inverse and apply a graph to the wrong version of the data.
  push(state: T, data?: Checkpoint | null): number[] {
    const release = this.branch();
    const drop = (entry: Entry<T>) => {
      if (entry.data) {
        this.bytes -= entry.data.bytes;
        release.push(entry.data.id);
      }
    };
    if (data === null) {
      this.undo.forEach(drop);
      this.undo = [];
      this.limited = true;
      return release;
    }
    this.undo.push({ state, data });
    this.bytes += data?.bytes ?? 0;
    if (this.bytes > undoBudget) {
      this.limited = true;
      let i = 0;
      while (this.bytes > undoBudget) {
        const oldest = this.undo[i++];
        if (!oldest) throw new Error("Invalid undo budget");
        drop(oldest);
      }
      this.undo.splice(0, i);
    }
    return release;
  }

  swapsData(direction: Direction) {
    return !!this[direction].at(-1)?.data;
  }

  async move(
    direction: Direction,
    current: T,
    restore: (state: T, data?: Checkpoint) => Promise<void>,
  ) {
    const source = this[direction];
    const target = direction === "undo" ? this.redo : this.undo;
    const entry = source.at(-1);
    if (!entry) throw new Error("Nothing to " + direction);
    // The worker swaps the buffers in place only after the target passes
    // its checks. Do not move this step if it rejects the request.
    await restore(entry.state, entry.data);
    source.pop();
    target.push({ state: current, data: entry.data });
    return entry.state;
  }
}
