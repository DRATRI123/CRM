import { describe, expect, it } from "vitest";

import type { Activity } from "@/lib/api";
import { compactCriteria, eventMessage, pageList, parseTags, query, scoreBand, toLocalInput } from "@/lib/crm";
import { navigation } from "@/lib/navigation";

const activity = (over: Partial<Activity>): Activity => ({
  id: "a",
  kind: "system",
  body: "x",
  event: null,
  data: {},
  occurred_at: "2026-12-17T10:00:00Z",
  author_user_id: null,
  author_name: null,
  lead_id: "l",
  customer_id: null,
  opportunity_id: null,
  edited: false,
  version: 1,
  can_edit: false,
  can_delete: false,
  ...over,
});

describe("crm helpers", () => {
  it("bands scores", () => {
    expect([0, 39, 40, 69, 70, 100].map(scoreBand)).toEqual(["cold", "cold", "warm", "warm", "hot", "hot"]);
  });

  it("builds query strings without empty values", () => {
    expect(query({ q: "a b", status: "", page: 2, tag: undefined, owner: null })).toBe("?q=a+b&page=2");
    expect(query({})).toBe("");
  });

  it("parses tags like the server does", () => {
    expect(parseTags(" vip, Vata ;vip\nnew", ["VIP"])).toEqual(["VIP", "Vata", "new"]);
    expect(parseTags("x".repeat(60))[0]).toHaveLength(40);
    expect(parseTags(Array.from({ length: 30 }, (_, i) => `t${i}`).join(","))).toHaveLength(20);
  });

  it("pages with gaps", () => {
    expect(pageList(1, 5)).toEqual([1, 2, 3, 4, 5]);
    expect(pageList(6, 20)).toEqual([1, null, 5, 6, 7, null, 20]);
    expect(pageList(1, 20)).toEqual([1, 2, null, 20]);
  });

  it("describes system events", () => {
    const names = (id: unknown) => (id === "u1" ? "Asha" : "—");
    const status = (s: string) => s.toUpperCase();
    expect(eventMessage(activity({ event: "created" }), names, status).key).toBe("crm.event.leadCreated");
    expect(eventMessage(activity({ event: "created", lead_id: null, customer_id: "c" }), names, status).key).toBe("crm.event.customerCreated");
    expect(eventMessage(activity({ event: "assigned", data: { to: "u1" } }), names, status)).toEqual({ key: "crm.event.assigned", vars: { name: "Asha" } });
    expect(eventMessage(activity({ event: "status_changed", data: { from: "new", to: "lost" } }), names, status).vars).toEqual({ from: "NEW", to: "LOST" });
    expect(eventMessage(activity({ event: "something_else" }), names, status).key).toBe("crm.event.other");
  });

  it("drops empty segment conditions", () => {
    expect(compactCriteria({ kind: undefined, tags_any: [], city: "  Surat ", inactive_days: 0, tags_all: ["a"] })).toEqual({ city: "Surat", tags_all: ["a"] });
  });

  it("formats datetime-local values", () => {
    expect(toLocalInput(new Date(2027, 0, 5, 9, 7))).toBe("2027-01-05T09:07");
  });

  it("lists the CRM screens in navigation", () => {
    const crm = navigation.find((s) => s.label === "nav.section.crm");
    expect(crm?.items.map((i) => i.href)).toEqual(["/crm", "/crm/leads", "/crm/customers", "/crm/settings"]);
  });
});

describe("sales timeline events", () => {
  it("describes opportunity and document events", () => {
    expect(eventMessage(activity({ lead_id: null, opportunity_id: "o", event: "created" }), () => "", (s) => s).key).toBe("crm.event.opportunityCreated");
    expect(eventMessage(activity({ event: "lost", data: { reason: "Price" } }), () => "", (s) => s)).toEqual({ key: "crm.event.lostBecause", vars: { reason: "Price" } });
    expect(eventMessage(activity({ event: "quote_sent", data: { number: "Q-2026-0001" } }), () => "", (s) => s)).toEqual({
      key: "crm.event.quote_sent",
      vars: { number: "Q-2026-0001" },
    });
  });
});
