import { describe, expect, it } from "vitest";

import { filterCommands, type Command } from "@/lib/commands";

const cmd = (id: string, label: string, keywords: string[] = []): Command => ({
  id,
  label,
  keywords,
  group: "navigate",
  run: () => {},
});

const all = [cmd("a", "System status", ["health"]), cmd("b", "Design system", ["tokens"]), cmd("c", "Theme: dark")];

describe("filterCommands", () => {
  it("returns everything for an empty query", () => {
    expect(filterCommands(all, "  ")).toHaveLength(3);
  });
  it("matches keywords and requires every token", () => {
    expect(filterCommands(all, "health").map((c) => c.id)).toEqual(["a"]);
    expect(filterCommands(all, "system tokens").map((c) => c.id)).toEqual(["b"]);
    expect(filterCommands(all, "zzz")).toEqual([]);
  });
  it("ranks label prefix matches first", () => {
    expect(filterCommands(all, "sys").map((c) => c.id)).toEqual(["a", "b"]);
    expect(filterCommands(all, "design").map((c) => c.id)[0]).toBe("b");
  });
});
