import type { DataCheckpoint, Samples } from "../wasm/projects.js";
import type { Graph, GraphOperation } from "./graph";
import type { Checkpoint, CommandReply } from "./messages";
import type { Column } from "./selection";

export const undoLimit = 100_000_000;
type Description = { name: string; summary: string; columns: Column[] };
type Entry = { data: DataCheckpoint; table: Description; bytes: number };

function metadata({ name, summary, columns }: Description) {
  let size = 256 + 2 * (name.length + summary.length);
  for (const column of columns) {
    size += 512;
    for (const value of Object.values(column))
      if (typeof value === "string") size += 2 * value.length;
  }
  return size;
}

// Each request replaces whole column descriptions. Keep the old ordering
// and source labels without retaining the active Samples object.
function describe({ name, summary, columns }: Description): Description {
  return { name, summary, columns };
}

/** Checkpoints remain local to this compute worker. Only the token and
 * its memory cost cross to the undo stack on the page.
 */
export class UndoData {
  private readonly entries = new Map<number, Entry>();
  private serial = 0;
  retained = 0;

  forget(ids: Iterable<number> = this.entries.keys()) {
    for (const id of ids) {
      const entry = this.entries.get(id);
      if (!entry) continue;
      entry.data.free();
      this.retained -= entry.bytes;
      this.entries.delete(id);
    }
  }

  size(samples: Samples, table: Description) {
    return samples.undo_bytes() + metadata(table);
  }

  remember(
    samples: Samples,
    table: Description,
    available: number,
    reserve = 0,
  ): Checkpoint | undefined {
    // One extra entry may exist until the page commits this action and
    // trims the chain. A rejected action must leave the old chain intact.
    const bytes = this.size(samples, table);
    if (
      bytes + reserve > undoLimit ||
      this.retained > undoLimit ||
      bytes > available
    )
      return;
    const data = samples.checkpoint(undoLimit);
    if (!data) return;
    const id = ++this.serial;
    this.entries.set(id, { data, table: describe(table), bytes });
    this.retained += bytes;
    return { id, bytes: bytes + reserve };
  }

  restore(
    samples: Samples,
    table: Description,
    id: number,
    graph: Graph | undefined,
    budget: number,
  ): CommandReply {
    const entry = this.entries.get(id);
    if (!entry) throw new Error("Undo entry expired");
    const bytes = this.size(samples, table);
    if (bytes > undoLimit || this.retained - entry.bytes > undoLimit)
      throw new Error("E5007: inverse exceeds the undo budget");
    const previous = describe(table);
    const operation = samples.restore_checkpoint(
      entry.data,
      graph && JSON.stringify(graph),
      budget,
    );
    this.retained += bytes - entry.bytes;
    Object.assign(table, entry.table);
    entry.table = previous;
    entry.bytes = bytes;
    const refresh = operation
      ? (JSON.parse(operation) as GraphOperation)
      : undefined;
    return {
      checkpoint: { id, bytes },
      columns: table.columns,
      summary: table.summary,
      sources: samples.source_names(),
      paths: samples.root_paths(),
      refreshed: refresh?.kind === "createGraph" ? refresh.graph : undefined,
    };
  }
}
