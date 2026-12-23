import init, { analyze } from "../wasm/lang.js";
import { inspect } from "./language";
import type {
  Analysis,
  LanguageRequest,
  LanguageReply,
  NameIndex,
} from "./language-messages";

const startup = init().catch(
  (error: unknown) => new Error("Cannot load language wasm", { cause: error }),
);
let index: NameIndex = { folder: "root", entries: [] };
let metadata: string | undefined;
let revision = 0;
let active: number | undefined;

function send(message: LanguageReply) {
  globalThis.postMessage(message, { transfer: [] });
}

globalThis.onmessage = async ({ data }: MessageEvent<LanguageRequest>) => {
  if (data.kind === "index") {
    if (data.revision > revision) {
      revision = data.revision;
      index = data.index ?? { folder: "root", entries: [] };
      metadata = JSON.stringify(data.index);
      active = undefined;
    }
    return;
  }
  if (data.kind === "cancel") {
    if (active === data.id) active = undefined;
    return;
  }
  const { id, document } = data;
  if (revision !== data.revision) return;
  active = id;
  const module = await startup;
  if (active !== id) return;
  try {
    if (module instanceof Error) throw module;
    // The checker resolves earlier statements against a local copy. Keep
    // these names in this worker and use them for this inspection only.
    const { registries, ...analysis } = JSON.parse(
      analyze(
        document.source,
        document.kind === "figf",
        metadata,
        document.cursor?.line,
      ),
    ) as Analysis & { registries?: Pick<NameIndex, "graphs" | "sources"> };
    send({
      kind: "result",
      id,
      revision,
      inspection: inspect(analysis, document, { ...index, ...registries }),
    });
  } catch (error) {
    send({
      kind: "failed",
      id,
      revision,
      message:
        error instanceof Error
          ? error.message
          : "Could not analyze the document",
    });
  } finally {
    active = undefined;
  }
};
