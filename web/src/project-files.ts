/** File System Access adapter for the shared project codec. Runs in the
 * compute worker. Only the picker and permission prompts run on the page. */
type Directory = FileSystemDirectoryHandle;
const manifest = "manifest.json";
const work = ".figlab-save";
const chunk = 128 * 1024;

function component(name: string) {
  if (!name || name.startsWith(".") || /[/\\:]/.test(name))
    throw new Error("Invalid project file name");
  return name;
}

async function optional<T>(promise: Promise<T>) {
  try {
    return await promise;
  } catch (error) {
    if (error instanceof DOMException && error.name === "NotFoundError")
      return undefined;
    throw error;
  }
}

async function handle(dir: Directory, path: string, create = false) {
  const parts = path.split("/").map(component);
  const file = parts.pop();
  if (!file) throw new Error("Missing file name");
  for (const name of parts)
    dir = await dir.getDirectoryHandle(name, { create });
  return dir.getFileHandle(file, { create });
}

async function write(dir: Directory, path: string, blob: Blob) {
  const target = await handle(dir, path, true);
  const out = await target.createWritable();
  try {
    for (let i = 0; i < blob.size; i += chunk)
      await out.write(blob.slice(i, i + chunk));
    await out.close();
  } catch (error) {
    await out.abort().catch(() => {});
    throw error;
  }
  return target.getFile();
}

async function equal(a: Blob, b: Blob) {
  if (a.size !== b.size) return false;
  for (let i = 0; i < a.size; i += chunk) {
    const left = new Uint8Array(await a.slice(i, i + chunk).arrayBuffer());
    const right = new Uint8Array(await b.slice(i, i + chunk).arrayBuffer());
    if (left.some((byte, j) => byte !== right[j])) return false;
  }
  return true;
}

async function json<T>(file: File) {
  if (file.size > 2_000_000_000) throw new Error("Oversized project metadata");
  return JSON.parse(await file.text()) as T;
}

export type Snapshot = {
  dir: Directory;
  revision: number;
  files: Map<string, File>;
  recovery: boolean;
};

export async function snapshot(dir: Directory): Promise<Snapshot> {
  const header = await (await handle(dir, manifest)).getFile();
  const { revision, graphs, procedures, formatVersion } = await json<{
    revision: number;
    formatVersion: number;
    graphs: string[];
    procedures: string[];
  }>(header);
  if (formatVersion !== 1 || !Number.isSafeInteger(revision) || revision < 1)
    throw new Error("Unsupported project format or revision");
  const files = new Map([[manifest, header]]);
  const journal = await optional(dir.getDirectoryHandle(work));
  const backup =
    journal && !(await optional(journal.getFileHandle("preparing")))
      ? await optional(journal.getDirectoryHandle(String(revision)))
      : undefined;
  async function include(path: string) {
    const old = backup && (await optional(handle(backup, path)));
    const file = await (old ?? (await handle(dir, path))).getFile();
    files.set(path, file);
    return file;
  }
  await include("sources.json");
  await include("history.figc");
  for (const id of graphs) await include("graphs/" + component(id) + ".json");
  for (const name of procedures) await include("procedures/" + component(name));
  // Only acquire Files for listed entries. The codec validates the original
  // metadata again, including duplicate names, types and storage limits.
  const pending = ["data"];
  while (pending.length) {
    const folder = pending.pop();
    if (!folder) break;
    const index = await include(folder + "/_folder.json");
    const { children } = await json<{
      children: { name: string; kind: string; text?: boolean }[];
    }>(index);
    for (const entry of children) {
      const base = folder + "/" + component(entry.name);
      if (entry.kind === "folder") pending.push(base);
      if (entry.kind === "array") {
        await include(base + ".json");
        await include(base + (entry.text ? ".meta.json" : ".npy"));
      }
    }
  }
  return { dir, revision, files, recovery: !!journal };
}

export function reader({ files }: Snapshot) {
  // This synchronous API is available only in workers.
  const { FileReaderSync } = globalThis as typeof globalThis & {
    FileReaderSync: new () => { readAsArrayBuffer(file: Blob): ArrayBuffer };
  };
  const input = new FileReaderSync();
  function required(path: string) {
    const file = files.get(path);
    if (!file) throw new Error("Missing file: " + path);
    return file;
  }
  return {
    size(path: string) {
      return required(path).size;
    },
    readAt(path: string, start: number, bytes: Uint8Array) {
      const slice = required(path).slice(start, start + bytes.length);
      bytes.set(new Uint8Array(input.readAsArrayBuffer(slice)));
      return slice.size;
    },
  };
}

export class Stage {
  private parts = new Map<string, Blob[]>();
  private current: Blob[] = [];

  constructor(
    private readonly previous?: Snapshot,
    private readonly removedGraph?: string,
  ) {}

  begin(path: string) {
    // Only a save without data changes supplies a previous snapshot.
    // Save As, imports and fits always stage the complete set.
    if (
      this.previous?.files.has(path) &&
      (path.startsWith("data/") || path.startsWith("procedures/"))
    )
      return false;
    this.current = [];
    this.parts.set(path, this.current);
    return true;
  }

  append(bytes: Uint8Array) {
    this.current.push(new Blob([new Uint8Array(bytes)]));
  }

  async save(dir: Directory, previous?: Snapshot): Promise<Snapshot> {
    const old =
      previous && (await dir.isSameEntry(previous.dir)) ? previous : undefined;
    if (old?.recovery || (await optional(dir.getDirectoryHandle(work))))
      throw new Error("Pending recovery. Save to a new folder.");
    if (!old) {
      const entries = dir as Directory & { keys(): AsyncIterable<string> };
      for await (const name of entries.keys())
        throw new Error(
          "Select an empty folder for a new project. Found " + name,
        );
    }
    const files = new Map(old?.files);
    // A text array and a numeric array use different payloads. Only
    // retire a tracked file if its replacement is part of this save.
    const retired = [...files.keys()].filter((path) => {
      if (this.parts.has(path)) return false;
      if (this.removedGraph && path === "graphs/" + this.removedGraph + ".json")
        return true;
      // A full save may replace a fit folder or remove a procedure.
      // The snapshot contains only files tracked by the old manifest.
      if (this.parts.has("data/_folder.json"))
        return path.startsWith("data/") || path.startsWith("procedures/");
      if (!path.startsWith("data/")) return false;
      if (path.endsWith(".npy"))
        return this.parts.has(path.slice(0, -4) + ".meta.json");
      if (path.endsWith(".meta.json"))
        return this.parts.has(path.slice(0, -10) + ".npy");
      return false;
    });
    for (const [path, file] of files) {
      if (this.parts.has(path)) continue;
      const entry = await handle(dir, path);
      const latest = await entry.getFile();
      if (
        latest.lastModified !== file.lastModified ||
        latest.size !== file.size
      )
        throw new Error("Project changed on disk. Reopen it before saving.");
      // Reading a slice also asks the browser to validate the File snapshot.
      await file.slice(0, 1).arrayBuffer();
    }
    const changed = new Map<string, Blob>();
    for (const [path, parts] of this.parts) {
      const original = files.get(path);
      const live = await optional(handle(dir, path));
      const next = new Blob(parts);
      if (original) {
        const latest = await live?.getFile();
        if (
          !latest ||
          latest.lastModified !== original.lastModified ||
          latest.size !== original.size ||
          !(await equal(original, latest))
        )
          throw new Error("Project changed on disk. Reopen it before saving.");
        if (path === manifest || (await equal(original, next))) continue;
      } else if (live) {
        throw new Error("Project file already exists: " + path);
      }
      changed.set(path, next);
    }
    if (old && !changed.size && !retired.length) return old;
    const revision = (old?.revision ?? 0) + 1;
    if (!Number.isSafeInteger(revision))
      throw new Error("Project revision overflow");
    const journal = await dir.getDirectoryHandle(work, { create: true });
    if (old) {
      // A new writable entry is empty until close. Do not let readers
      // treat an interrupted backup as a committed file.
      await journal.getFileHandle("preparing", { create: true });
      const backup = await journal.getDirectoryHandle(String(old.revision), {
        create: true,
      });
      for (const path of [...changed.keys(), ...retired]) {
        const file = old.files.get(path);
        if (file) await write(backup, path, file);
      }
      await journal.removeEntry("preparing");
    }
    changed.delete(manifest);
    changed.set(manifest, new Blob(this.parts.get(manifest)));
    for (const path of retired) {
      const parts = path.split("/").map(component);
      const file = parts.pop();
      if (!file) throw new Error("Missing file name");
      let parent = dir;
      for (const name of parts) parent = await parent.getDirectoryHandle(name);
      await parent.removeEntry(file);
      files.delete(path);
    }
    for (const [path, bytes] of changed)
      files.set(path, await write(dir, path, bytes));
    // The manifest already committed. A failed cleanup requires Save As
    // but must not discard the history just written to disk.
    const recovery = await dir.removeEntry(work, { recursive: true }).then(
      () => false,
      () => true,
    );
    return { dir, files, revision, recovery };
  }
}
