import { describe, expect, it } from "vitest";

import type { SourceInfo } from "@/lib/api";
import { ENUM_LABELS, delta, fitsViz, formatValue, groupingFor, niceTicks, pointLabel, recordHref, timeLabel, withRange } from "@/lib/analytics";
import { translate, type MessageKey } from "@/lib/i18n";

const t = (k: MessageKey) => translate("en", k);

const leads: SourceInfo = {
  key: "leads",
  record: "lead",
  measures: [
    { key: "count", kind: "count", additive: true },
    { key: "conversion_rate", kind: "percent", additive: false },
  ],
  dims: [{ key: "status", kind: "enum", values: ["new", "won"], person: false }],
  dates: ["created"],
};

describe("analytics helpers", () => {
  it("matches the API's chart rules", () => {
    expect(fitsViz("kpi", null, "count")).toBe(true);
    expect(fitsViz("kpi", "month", "count")).toBe(true);
    expect(fitsViz("kpi", "status", "count")).toBe(false);
    expect(fitsViz("line", "status", "count")).toBe(false);
    expect(fitsViz("line", "week", "count")).toBe(true);
    expect(fitsViz("donut", "month", "count")).toBe(false);
    expect(fitsViz("column", "status", "count")).toBe(true);
    expect(fitsViz("forecast", "month", "money")).toBe(true);
    expect(fitsViz("forecast", "month", "percent")).toBe(false);
    expect(fitsViz("forecast", "week", "count")).toBe(false);
    expect(fitsViz("table", null, "count")).toBe(true);
  });

  it("picks a fitting grouping when the chart changes", () => {
    expect(groupingFor("donut", "month", leads)).toBe("status");
    expect(groupingFor("line", "status", leads)).toBe("month");
    expect(groupingFor("kpi", "status", leads)).toBeNull();
    expect(groupingFor("column", "status", leads)).toBe("status");
  });

  it("formats measures by kind in the reader's locale", () => {
    expect(formatValue("en", "120000.50", "money", "INR")).toBe("₹1,20,000.50");
    expect(formatValue("en", "1500000", "money", "INR", true)).toMatch(/^₹15(\.0)?L$/);
    expect(formatValue("en", "66.7", "percent", null)).toBe("66.7%");
    expect(formatValue("en", "12", "count", null)).toBe("12");
    expect(formatValue("en", null, "count", null)).toBe("—");
    expect(formatValue("hi", "1234567", "count", null)).toBe("12,34,567");
  });

  it("compares periods in percent, rates in points", () => {
    expect(delta("150", "100", "count")).toEqual({ change: 50, points: false });
    expect(delta("50", "100", "money")).toEqual({ change: -50, points: false });
    expect(delta("66.7", "50", "percent")).toEqual({ change: 16.7, points: true });
    expect(delta("5", "0", "count")).toBeNull();
    expect(delta("0", "0", "count")).toEqual({ change: 0, points: false });
    expect(delta("5", null, "count")).toBeNull();
  });

  it("labels time buckets and enum values", () => {
    expect(timeLabel("en", "2026-12-01", "month")).toBe("Dec 2026");
    expect(timeLabel("en", "2026-12-01", "month", true)).toBe("Dec");
    expect(timeLabel("en", "2026-10-01", "quarter")).toBe("Q4 2026");
    expect(timeLabel("en", "2026-12-14", "week")).toBe("14 Dec");
    expect(pointLabel({ key: "won", label: null, value: "1" }, "status", "en", t)).toBe("Won");
    expect(pointLabel({ key: null, label: null, value: "1" }, "owner", "en", t)).toBe("Not set");
    expect(pointLabel({ key: "u1", label: "Priya Shah", value: "1" }, "owner", "en", t)).toBe("Priya Shah");
    expect(pointLabel({ key: "2026-12-01", label: null, value: "1" }, "month", "en", t)).toBe("Dec 2026");
    for (const k of Object.values(ENUM_LABELS)) expect(t(k)).not.toBe(k);
  });

  it("builds nice axis ticks that cover the data", () => {
    expect(niceTicks(0, 95)).toEqual([0, 25, 50, 75, 100]);
    expect(niceTicks(0, 0)).toEqual([0, 0.25, 0.5, 0.75, 1]);
    const t2 = niceTicks(-30, 70);
    expect(t2[0]).toBeLessThanOrEqual(-30);
    expect(t2[t2.length - 1]).toBeGreaterThanOrEqual(70);
  });

  it("links drilled records and applies a dashboard-wide period", () => {
    expect(recordHref("quotation", "q1")).toBe("/sales/quote?id=q1");
    expect(recordHref("order", "o1")).toBe("/sales/order?id=o1");
    expect(recordHref("leave", "l1")).toBe("/hr/leave");
    expect(recordHref("unknown", "x")).toBeNull();
    const spec = { source: "leads", measure: "count", range: { preset: "last_30_days" as const }, filters: [], compare: true };
    expect(withRange(spec, null)).toBe(spec);
    expect(withRange(spec, "this_year").range).toEqual({ preset: "this_year" });
  });
});
