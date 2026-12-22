import { entries } from "../../spec/commands.json";
export { colors } from "../../spec/commands.json";

export type Field = {
  name: string;
  type: string | string[];
  doc: string;
  prefix?: string;
  dims?: number[];
  named?: boolean;
  optional?: boolean;
  required?: boolean;
  of?: string;
  default?: string | number | boolean;
  values?: string[];
  min?: number;
  max?: number;
};

type Item = { name: string; doc: string; unit?: string };

export type Topic = {
  name: string;
  kind: string;
  doc: string;
  args?: Field[];
  options?: Field[];
  returns?: { type: string; doc: string };
  examples?: string[];
  creates?: {
    kind: string;
    doc: string;
    name_from?: string[];
    contents?: (Item & { kind: string })[];
  }[];
  inputs?: string[];
  body?: string;
  params?: (Item & { constraint?: string })[];
  guess?: string;
  derived?: (Item & { expr: string })[];
};

// The schema and tools/check-spec.mjs validate the table before release.
export const topics: readonly Topic[] = entries;

export function findTopics(query: string) {
  const term = query.trim().toLowerCase();
  return topics.filter((item) =>
    [
      item.name,
      item.doc,
      ...[...(item.args ?? []), ...(item.options ?? [])].map(
        (field) => field.name,
      ),
    ].some((text) => text.toLowerCase().includes(term)),
  );
}

export function fieldType(field: Field) {
  const types = [field.type]
    .flat()
    .map((t) =>
      field.of && (t === "list" || t === "record") ? t + " of " + field.of : t,
    );
  const shape = field.dims?.map((d) => String(d) + "D").join(" or ");
  return [shape, types.join(" or ")].filter(Boolean).join(" ");
}

export function defaultText(field: Field) {
  return field.type === "string"
    ? JSON.stringify(field.default)
    : String(field.default);
}
