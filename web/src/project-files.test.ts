import { expect, it } from "vitest";
import { snapshot, Stage } from "./project-files";

// Model the File System Access rule that creation publishes an empty
// file, but writes to its stream take effect only on close.
function folder(fail: string, graphs: string[] = []) {
  const files = new Map<string, File>();
  const directories = new Set(["", "data/", "graphs/"]);
  function put(path: string, data: BlobPart) {
    files.set(path, new File([data], path));
  }
  function missing(): Promise<never> {
    return Promise.reject(new DOMException("No entry", "NotFoundError"));
  }
  function dir(prefix: string): FileSystemDirectoryHandle {
    return {
      isSameEntry(other: unknown) {
        return Promise.resolve(other === this);
      },
      getDirectoryHandle(
        name: string,
        options?: FileSystemGetDirectoryOptions,
      ) {
        const path = prefix + name + "/";
        if (options?.create) directories.add(path);
        if (!directories.has(path)) return missing();
        return Promise.resolve(dir(path));
      },
      removeEntry(name: string, options?: FileSystemRemoveOptions) {
        if (options?.recursive) {
          const tree = prefix + name + "/";
          for (const path of directories)
            if (path.startsWith(tree)) directories.delete(path);
          for (const path of files.keys())
            if (path.startsWith(tree)) files.delete(path);
        }
        files.delete(prefix + name);
        return Promise.resolve();
      },
      getFileHandle(name: string, options?: FileSystemGetFileOptions) {
        const path = prefix + name;
        if (!files.has(path)) {
          if (!options?.create) return missing();
          put(path, "");
        }
        return Promise.resolve({
          getFile() {
            return Promise.resolve(files.get(path) ?? missing());
          },
          createWritable() {
            const parts: Blob[] = [];
            return Promise.resolve({
              write(part: Blob) {
                expect(part.size).toBeLessThanOrEqual(128 * 1024);
                parts.push(part);
                return Promise.resolve();
              },
              abort() {
                parts.length = 0;
                return Promise.resolve();
              },
              close() {
                if (path === fail)
                  return Promise.reject(new Error("Disk full"));
                put(path, new Blob(parts));
                return Promise.resolve();
              },
            });
          },
        });
      },
    } as unknown as FileSystemDirectoryHandle;
  }
  put(
    "manifest.json",
    JSON.stringify({
      formatVersion: 1,
      revision: 1,
      graphs,
      procedures: [],
    }),
  );
  put("data/_folder.json", '{"children":[]}');
  put("sources.json", "[]");
  put("history.figc", "source raw\n");
  for (const graph of graphs) put("graphs/" + graph + ".json", graph);
  return dir("");
}

function graphSave(graphs: string[], revision: number, removed?: string) {
  const stage = new Stage(undefined, removed);
  const encode = (path: string, value: string) => {
    stage.begin(path);
    stage.append(new TextEncoder().encode(value));
  };
  for (const id of graphs) encode("graphs/" + id + ".json", id);
  encode(
    "manifest.json",
    JSON.stringify({ formatVersion: 1, revision, graphs, procedures: [] }),
  );
  return stage;
}

it("retires only the undone graph and allows redo to save it again", async () => {
  const dir = folder("", ["first", "second"]);
  const before = await snapshot(dir);
  const undo = await graphSave(["second"], 2, "first").save(dir, before);
  expect(undo.files.has("graphs/first.json")).toBe(false);
  expect(undo.files.get("graphs/second.json")).toBe(
    before.files.get("graphs/second.json"),
  );
  await graphSave(["first", "second"], 3).save(dir, undo);
  const restored = await snapshot(dir);
  expect(restored.revision).toBe(3);
  expect(await restored.files.get("graphs/first.json")?.text()).toBe("first");
});

it("recovers a removed graph if the manifest did not commit", async () => {
  const dir = folder("manifest.json", ["first"]);
  const before = await snapshot(dir);
  await expect(graphSave([], 2, "first").save(dir, before)).rejects.toThrow(
    "Disk full",
  );
  const recovered = await snapshot(dir);
  expect(recovered.revision).toBe(1);
  expect(await recovered.files.get("graphs/first.json")?.text()).toBe("first");
});

it.each([".figlab-save/1/history.figc", "history.figc", "manifest.json"])(
  "opens the committed history after a failed write to %s",
  async (fail) => {
    const dir = folder(fail);
    const before = await snapshot(dir);
    const stage = new Stage();
    stage.begin("history.figc");
    stage.append(new Uint8Array(300000));
    stage.begin("manifest.json");
    stage.append(new TextEncoder().encode("{}"));
    await expect(stage.save(dir, before)).rejects.toThrow("Disk full");
    const recovered = await snapshot(dir);
    expect(recovered.revision).toBe(1);
    expect(await recovered.files.get("history.figc")?.text()).toBe(
      "source raw\n",
    );
    await expect(stage.save(dir, recovered)).rejects.toThrow(
      "Pending recovery",
    );
  },
);
