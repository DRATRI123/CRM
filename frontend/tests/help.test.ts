import { describe, expect, it } from "vitest";

import { allHelpTopics, helpFor, helpGroups } from "@/lib/help";
import { navigation } from "@/lib/navigation";

describe("in-app help", () => {
  it("covers every section in the navigation", () => {
    const missing = navigation
      .flatMap((s) => s.items.map((i) => i.href))
      .filter((href) => !["/help", "/design"].includes(href))
      .filter((href) => !helpFor(href));
    expect(missing).toEqual([]);
  });

  it("uses the list's help on detail pages and the closest section otherwise", () => {
    expect(helpFor("/crm/lead")?.href).toBe("/crm/leads");
    expect(helpFor("/sales/quote")?.href).toBe("/sales/quotes");
    expect(helpFor("/automation/workflow")?.href).toBe("/automation");
    expect(helpFor("/account/security")?.href).toBe("/account/security");
    expect(helpFor("/")?.href).toBe("/");
  });

  it("lists every topic exactly once in the guide", () => {
    const listed = helpGroups().flatMap((g) => g.topics.map((t) => t.href));
    expect(listed.sort()).toEqual(allHelpTopics.map((t) => t.href).sort());
    for (const t of allHelpTopics) {
      expect(t.steps.length).toBeGreaterThan(0);
      expect(t.useCases.length).toBeGreaterThan(0);
    }
  });
});
