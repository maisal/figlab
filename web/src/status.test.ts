import { expect, it } from "vitest";
import { statusMessage } from "./status";

it("keeps the file diagnostic and handles an unknown failure", () => {
  expect(statusMessage(new Error("Invalid header"))).toBe("Invalid header");
  expect(statusMessage(null)).toContain("ascending X");
});
