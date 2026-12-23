import type { Overrides } from "./messages";

/** A drop grants one file. A user-selected directory can resolve other names. */
export type SourceBinding = FileSystemDirectoryHandle | File;

type ReadableDirectory = FileSystemDirectoryHandle & {
  queryPermission?: (options: { mode: "read" }) => Promise<PermissionState>;
  values: () => AsyncIterableIterator<FileSystemHandle>;
};

export async function checkSource(binding: SourceBinding): Promise<void> {
  if (!("getFileHandle" in binding)) return;
  const directory = binding as ReadableDirectory;
  if (directory.queryPermission) {
    if ((await directory.queryPermission({ mode: "read" })) !== "granted")
      throw new Error("Source permission denied");
  } else {
    // A worker cannot open a picker. Probe access on older handles.
    const entries = directory.values();
    try {
      await entries.next();
    } finally {
      await entries.return?.();
    }
  }
}

export class Sources {
  private readonly bindings: Map<string, SourceBinding>;

  constructor(bindings?: ReadonlyMap<string, SourceBinding>) {
    this.bindings = new Map(bindings);
  }

  async bind(name: string, binding: SourceBinding): Promise<void> {
    await checkSource(binding);
    this.bindings.set(name, binding);
  }

  /** Only an identical File object proves this is the same drop. */
  drop(file: File): string {
    for (const [name, binding] of this.bindings) {
      if (binding === file) return name;
    }
    const used = new Set(
      Array.from(this.bindings.keys(), (key) => key.toLowerCase()),
    );
    let name = "raw";
    for (let i = 2; used.has(name); i++) name = "raw" + String(i);
    this.bindings.set(name, file);
    return name;
  }

  async resolve(name: string): Promise<SourceBinding> {
    const binding = this.bindings.get(name);
    if (!binding) throw new Error("Source is not connected");
    await checkSource(binding);
    return binding;
  }

  entries(): IterableIterator<[string, SourceBinding]> {
    return this.bindings.entries();
  }
}

export async function listFiles(binding: SourceBinding, check: () => void) {
  if (!("getFileHandle" in binding)) return [binding.name];
  const names: string[] = [];
  for await (const handle of (binding as ReadableDirectory).values()) {
    check();
    if (handle.kind === "file") names.push(handle.name);
  }
  return names;
}

export async function sourceFile(
  binding: SourceBinding,
  name: string,
): Promise<File> {
  const file =
    "getFileHandle" in binding
      ? await (await binding.getFileHandle(name)).getFile()
      : binding;
  if (file.name !== name) throw new Error("File is outside the source grant");
  return file;
}

function quoted(value: string) {
  if (/[\r\n]/.test(value)) throw new Error("Cannot record a multiline value");
  return '"' + value.replaceAll('"', '""') + '"';
}

function identifier(name: string) {
  if (!/^[A-Za-z][A-Za-z0-9_]{0,254}$/.test(name))
    throw new Error("Invalid name");
  return name;
}

/** Record the accepted full read. Detection results belong in the notes.
 * Always replay final local names, including generated names for repeated labels.
 */
export function replayLoad(
  fileName: string,
  source: string,
  into: string,
  columns: readonly { name: string }[],
  overrides: Overrides = {},
  replace = false,
): string {
  if (
    !fileName ||
    fileName === "." ||
    fileName === ".." ||
    /[\\/:*?]/.test(fileName) ||
    fileName.includes("\0")
  )
    throw new Error("Cannot record this file name");
  const words = ["load", quoted(fileName), "from=" + identifier(source)];
  // Quick Plot accepted this file as text even if its extension suggests NumPy.
  if (fileName.toLowerCase().endsWith(".npy")) words.push("format=csv");
  for (const key of ["header", "skip", "sep", "decimal"] as const) {
    if (overrides[key] !== undefined)
      words.push(key + "=" + String(overrides[key]));
  }
  if (overrides.comment !== undefined)
    words.push("comment=" + quoted(overrides.comment));
  if (overrides.encoding !== undefined)
    words.push("encoding=" + overrides.encoding);
  if (overrides.missing !== undefined)
    words.push("missing=[" + overrides.missing.map(quoted).join(", ") + "]");
  words.push(
    "names=[" +
      columns.map((column) => identifier(column.name)).join(", ") +
      "]",
  );
  words.push("into=" + into.split(".").map(identifier).join("."));
  if (replace) words.push("replace=true");
  return words.join(" ");
}
