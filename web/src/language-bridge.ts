import type {
  DocumentQuery,
  Entry,
  Inspection,
  LanguageRequest,
  LanguageReply,
  NameIndex,
} from "./language-messages";

// A caller may supply a richer object than the declared TypeScript type.
// Project only metadata before structured clone can copy any array contents.
function metadata(entry: Entry): Entry {
  const { kind, path } = entry;
  if (typeof path !== "string") throw new TypeError("Invalid name");
  switch (kind) {
    case "array": {
      const { type, shape, coordinates } = entry;
      if (
        typeof type !== "string" ||
        !Array.isArray(shape) ||
        !Array.isArray(coordinates) ||
        shape.length < 1 ||
        shape.length > 4 ||
        coordinates.length !== shape.length ||
        !shape.every((n) => Number.isSafeInteger(n) && n >= 0) ||
        !coordinates.every((flag) => typeof flag === "boolean")
      )
        throw new TypeError("Invalid dimensions");
      return {
        kind,
        path,
        type,
        shape: [...shape],
        coordinates: [...coordinates],
      };
    }
    case "folder":
      return { kind, path };
    case "variable":
      if (!["number", "string"].includes(entry.type))
        throw new TypeError("Invalid variable");
      return { kind, path, type: entry.type };
    case "function": {
      const { inputs, params, help } = entry;
      if (
        (help !== undefined && typeof help !== "string") ||
        ![inputs, params].every(
          (names) =>
            Array.isArray(names) &&
            names.every((name) => typeof name === "string"),
        )
      )
        throw new TypeError("Invalid signature");
      return {
        kind,
        path,
        inputs: [...inputs],
        params: [...params],
        ...(help !== undefined && { help }),
      };
    }
    default:
      throw new TypeError("Invalid index entry");
  }
}

/** One active editor. Edits, cursor moves and index replacements supersede pending work. */
export function createLanguageBridge() {
  const worker = new Worker(new URL("./language.worker.ts", import.meta.url), {
    type: "module",
  });
  let revision = 0;
  let nextId = 0;
  let closed: Error | undefined;
  let pending:
    | {
        id: number;
        resolve: (value: Inspection) => void;
        reject: (error: unknown) => void;
        cleanup: () => void;
      }
    | undefined;

  function send(message: LanguageRequest) {
    worker.postMessage(message);
  }

  function cancel() {
    if (!pending) return;
    const { id, cleanup, reject } = pending;
    pending = undefined;
    cleanup();
    reject(new DOMException("Language request cancelled", "AbortError"));
    send({ kind: "cancel", id });
  }

  function stop(error: Error) {
    if (closed) return;
    closed = error;
    pending?.cleanup();
    pending?.reject(error);
    pending = undefined;
    worker.terminate();
  }

  worker.onerror = (event) => {
    stop(new Error(event.message || "Language worker failed"));
  };
  worker.onmessageerror = () => {
    stop(new Error("Invalid language worker message"));
  };
  worker.onmessage = ({ data }: MessageEvent<LanguageReply>) => {
    if (!pending || pending.id !== data.id || revision !== data.revision)
      return;
    const { cleanup, resolve, reject } = pending;
    pending = undefined;
    cleanup();
    if (data.kind === "failed") reject(new Error(data.message));
    else resolve(data.inspection);
  };

  return {
    replaceIndex(version: number, index: NameIndex) {
      if (closed) throw closed;
      if (!Number.isSafeInteger(version) || version <= revision) return false;
      if (typeof index.folder !== "string" || !Array.isArray(index.entries))
        throw new TypeError("Invalid index");
      const snapshot = {
        folder: index.folder,
        entries: index.entries.map(metadata),
      };
      cancel();
      send({ kind: "index", revision: version, index: snapshot });
      revision = version;
      return true;
    },
    inspect({ kind, source, cursor }: DocumentQuery, signal?: AbortSignal) {
      return new Promise<Inspection>((resolve, reject) => {
        if (closed) throw closed;
        signal?.throwIfAborted();
        if (
          !["figc", "figf"].includes(kind) ||
          typeof source !== "string" ||
          (cursor &&
            (!Number.isSafeInteger(cursor.line) ||
              cursor.line < 1 ||
              !Number.isSafeInteger(cursor.column) ||
              cursor.column < 1))
        )
          throw new TypeError("Invalid document");
        cancel();
        const id = ++nextId;
        const document = {
          kind,
          source,
          cursor: cursor && { line: cursor.line, column: cursor.column },
        };
        const cleanup = () => signal?.removeEventListener("abort", cancel);
        pending = { id, resolve, reject, cleanup };
        signal?.addEventListener("abort", cancel, { once: true });
        try {
          send({ kind: "inspect", id, revision, document });
        } catch (error) {
          cleanup();
          pending = undefined;
          reject(
            error instanceof Error
              ? error
              : new Error("Cannot send the document"),
          );
        }
      });
    },
    dispose() {
      stop(new Error("Language bridge closed"));
    },
  };
}
