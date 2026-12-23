import {
  CsvInput,
  type FunctionSession,
  type PendingImport,
} from "../wasm/compute.js";
import { listFiles, sourceFile, type Sources } from "./source";

async function access<T>(pending: PendingImport, action: () => T | Promise<T>) {
  try {
    return await action();
  } catch (error) {
    throw new Error(
      pending.failure(error instanceof Error ? error.message : String(error)),
      { cause: error },
    );
  }
}

/** Read bytes only in the worker. Rebuild the memory view after each await
 * because another allocation may have grown the WebAssembly memory.
 */
async function read(
  memory: WebAssembly.Memory,
  pending: PendingImport,
  Input: typeof CsvInput,
  file: File,
  check: () => void,
) {
  if (
    !Number.isSafeInteger(file.size) ||
    file.size < 0 ||
    file.size > pending.input_limit()
  )
    throw new Error(pending.failure("file exceeds the import memory budget"));
  const input = await access(pending, () => new Input(file.size));
  const chunk = 1024 * 1024;
  try {
    for (let start = 0; start < file.size; start += chunk) {
      const end = Math.min(start + chunk, file.size);
      const bytes = await access(pending, () =>
        file.slice(start, end).arrayBuffer(),
      );
      check();
      if (bytes.byteLength !== end - start)
        throw new Error(pending.failure("file changed during read"));
      new Uint8Array(
        memory.buffer,
        input.address() + start,
        bytes.byteLength,
      ).set(new Uint8Array(bytes));
    }
  } catch (error) {
    input.free();
    throw error;
  }
  pending.push(input, BigInt(file.lastModified));
}

export async function runImport(
  session: Pick<FunctionSession, "start_import" | "finish_import">,
  memory: WebAssembly.Memory,
  sources: Sources,
  command: string,
  occupied: number,
  check: () => void,
  Input: typeof CsvInput = CsvInput,
): Promise<string[]> {
  const pending = session.start_import(command, occupied);
  try {
    const binding = await access(pending, () =>
      sources.resolve(pending.source()),
    );
    check();
    const pattern = pending.pattern();
    if (pattern !== undefined) {
      const names = pattern.includes("*")
        ? await access(pending, () => listFiles(binding, check))
        : [];
      check();
      pending.select(names);
      for (
        let name = pending.next_file();
        name !== undefined;
        name = pending.next_file()
      ) {
        const file = await access(pending, () => sourceFile(binding, name));
        check();
        await read(memory, pending, Input, file, check);
      }
    }
    // The last decode was synchronous. Process cancellation posted during it
    // before publishing any part of the batch.
    await new Promise<void>((resolve) => setTimeout(resolve, 0));
    check();
  } catch (error) {
    pending.free();
    check();
    throw error;
  }
  return session.finish_import(pending);
}
