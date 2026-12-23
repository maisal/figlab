import { describe, expect, it, vi } from "vitest";
import { listFiles, replayLoad, sourceFile, Sources } from "./source";

describe("source grants", () => {
  it("keeps a grant for corrections and never aliases a new drop with the same name", async () => {
    const sources = new Sources();
    const first = new File(["x,y\n1,2"], "pulse.csv");
    const second = new File(["x,y\n3,4"], "pulse.csv");
    expect(sources.drop(first)).toBe("raw");
    expect(sources.drop(second)).toBe("raw2");
    expect(sources.drop(first)).toBe("raw");
    const initial = await sources.resolve("raw");
    expect(await sourceFile(initial, "pulse.csv")).toBe(first);
    await expect(sourceFile(initial, "other.csv")).rejects.toThrow("grant");
    await expect(sources.resolve("unknown")).rejects.toThrow("not connected");
  });

  it("skips existing grant names even when their case differs", () => {
    const sources = new Sources(
      new Map([
        ["RAW", new File([], "first.csv")],
        ["Raw2", new File([], "second.csv")],
      ]),
    );
    expect(sources.drop(new File([], "third.csv"))).toBe("raw3");
  });

  it("checks permission again before replay and leaves refused replacements unbound", async () => {
    const file = new File(["x,y\n1,2"], "pulse.csv");
    const permission = vi.fn().mockResolvedValue("granted");
    const directory = {
      queryPermission: permission,
      getFileHandle: vi
        .fn()
        .mockResolvedValue({ getFile: () => Promise.resolve(file) }),
      async *values() {
        await Promise.resolve();
        yield { kind: "file", name: file.name };
        yield { kind: "directory", name: "nested" };
      },
    } as unknown as FileSystemDirectoryHandle;
    const sources = new Sources();
    await sources.bind("raw", directory);
    const binding = await sources.resolve("raw");
    expect(await sourceFile(binding, file.name)).toBe(file);
    expect(await listFiles(binding, () => {})).toEqual([file.name]);
    permission.mockResolvedValue("denied");
    await expect(sources.resolve("raw")).rejects.toThrow("denied");
    await expect(sources.bind("other", directory)).rejects.toThrow("denied");
    expect([...sources.entries()].map(([name]) => name)).toEqual(["raw"]);
  });
});

describe("recording Quick Plot", () => {
  const columns = ["x", "rate", "col3", "col4", "col5"].map((name) => ({
    name,
  }));

  it("records all assigned names while keeping automatic options implicit", () => {
    expect(replayLoad("pulse.csv", "raw", "root.scan1", columns)).toBe(
      'load "pulse.csv" from=raw names=[x, rate, col3, col4, col5] into=root.scan1',
    );
    expect(
      replayLoad('a"b.csv', "raw", "root", columns, { missing: ['a"b'] }),
    ).toBe(
      'load "a""b.csv" from=raw missing=["a""b"] names=[x, rate, col3, col4, col5] into=root',
    );
    expect(replayLoad("text.NpY", "raw", "root", columns)).toBe(
      'load "text.NpY" from=raw format=csv names=[x, rate, col3, col4, col5] into=root',
    );
    expect(() => replayLoad("*.csv", "raw", "root", columns)).toThrow();
    expect(() =>
      replayLoad("a.csv", "raw", "root\nsource other", columns),
    ).toThrow();
  });

  it("keeps zero counts, disabled comments and an empty marker list", () => {
    expect(
      replayLoad(
        "pulse.csv",
        "raw",
        "root.scan1",
        columns,
        {
          header: 0,
          skip: 0,
          sep: "tab",
          decimal: "comma",
          comment: "",
          encoding: "shift_jis",
          missing: [],
        },
        true,
      ),
    ).toBe(
      'load "pulse.csv" from=raw header=0 skip=0 sep=tab decimal=comma comment="" encoding=shift_jis missing=[] names=[x, rate, col3, col4, col5] into=root.scan1 replace=true',
    );
  });
});
