import type { Topic, Field } from "./catalog";

export type FunctionEntry = {
  kind: "function";
  path: string;
  inputs: string[];
  params: string[];
  /** Plain text from the checked project catalog. */
  help?: string;
};

/** Paths are absolute. Functions have global names and ordered arguments. */
export type Entry =
  | {
      kind: "array";
      path: string;
      type: string;
      shape: number[];
      coordinates: boolean[];
    }
  | { kind: "variable"; path: string; type: "number" | "string" }
  | { kind: "folder"; path: string }
  | FunctionEntry;

export type NameIndex = {
  folder: string;
  entries: Entry[];
  /** Omit a registry when it is unknown. An empty registry is authoritative. */
  sources?: string[];
  /** Each graph name maps to the names of its traces. */
  graphs?: Record<string, string[]>;
};

/** One-based physical positions in Unicode code points, excluding the initial BOM. */
export type Position = { line: number; column: number };
export type DocumentQuery = {
  kind: "figc" | "figf";
  source: string;
  cursor?: Position;
};
export type Token = Position & {
  end: number;
  statement: number;
  role:
    | "keyword"
    | "command"
    | "option"
    | "name"
    | "length"
    | "number"
    | "symbol"
    | "color"
    | "string"
    | "comment"
    | "invalid";
  text: string;
};
export type Analysis = {
  tokens: Token[];
  diagnostics: (Position & { code: string; message: string })[];
};

export type Suggestion = {
  label: string;
  kind: string;
  topic?: Topic;
  field?: Field;
  entry?: Entry;
};

export type Inspection = Analysis & {
  hover?: Suggestion;
  completion?: { from: number; to: number; items: Suggestion[] };
};

export type LanguageRequest =
  | { kind: "index"; revision: number; index: NameIndex | undefined }
  | { kind: "inspect"; id: number; revision: number; document: DocumentQuery }
  | { kind: "cancel"; id: number };

export type LanguageReply = { id: number; revision: number } & (
  | { kind: "result"; inspection: Inspection }
  | { kind: "failed"; message: string }
);
