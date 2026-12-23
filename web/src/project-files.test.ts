import { expect, it } from "vitest";
import { snapshot, Stage } from "./project-files";

// Model the File System Access rule that creation publishes an empty
// file, but writes to its stream take effect only on close.
function folder(fail: string) {
  const files = new Map<string, File>();
  const directories = new Set(["", "data/"]);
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
      removeEntry(name: string) {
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
      graphs: [],
      procedures: [],
    }),
  );
  put("data/_folder.json", '{"children":[]}');
  put("sources.json", "[]");
  put("history.figc", "source raw\n");
  return dir("");
}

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
