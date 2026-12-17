import { describe, expect, it } from "vitest";

import { addDays, clock, daysBetween, elapsedMinutes, formatMinutes, ganttBar, ganttRange, minutesByDay, monthGrid, parseDuration, progress, weekDays, weekStart } from "@/lib/work";

describe("durations", () => {
  it("formats minutes", () => {
    expect(formatMinutes(0)).toBe("0m");
    expect(formatMinutes(45)).toBe("45m");
    expect(formatMinutes(60)).toBe("1h");
    expect(formatMinutes(95)).toBe("1h 35m");
  });
  it("parses what people type", () => {
    expect(parseDuration("90")).toBe(90);
    expect(parseDuration("1h")).toBe(60);
    expect(parseDuration("1.5h")).toBe(90);
    expect(parseDuration("1:30")).toBe(90);
    expect(parseDuration("1h 30m")).toBe(90);
    expect(parseDuration("1h30")).toBe(90);
    expect(parseDuration("45m")).toBe(45);
    expect(parseDuration("45 min")).toBe(45);
    expect(parseDuration("")).toBeNull();
    expect(parseDuration("soon")).toBeNull();
    expect(parseDuration("1:75")).toBeNull();
  });
  it("measures a running timer", () => {
    const now = new Date("2026-12-17T10:00:00Z");
    expect(elapsedMinutes("2026-12-17T08:29:30Z", now)).toBe(90);
    expect(clock("2026-12-17T08:59:55Z", now)).toBe("01:00:05");
    expect(elapsedMinutes("2026-12-17T11:00:00Z", now)).toBe(0);
  });
});

describe("calendar maths", () => {
  it("moves across months and weeks", () => {
    expect(addDays("2026-12-30", 3)).toBe("2027-01-02");
    expect(daysBetween("2026-12-30", "2027-01-02")).toBe(3);
    expect(weekStart("2026-12-17")).toBe("2026-12-14");
    expect(weekStart("2026-12-14")).toBe("2026-12-14");
    expect(weekStart("2026-12-20")).toBe("2026-12-14");
    expect(weekDays("2026-12-14")).toHaveLength(7);
    expect(weekDays("2026-12-14")[6]).toBe("2026-12-20");
  });
  it("builds a Monday-first month grid", () => {
    const g = monthGrid(2026, 11); // December 2026 starts on a Tuesday
    expect(g[0]).toBe("2026-11-30");
    expect(g.length % 7).toBe(0);
    expect(g).toContain("2026-12-31");
    expect(g[g.length - 1]).toBe("2027-01-03");
  });
});

describe("gantt", () => {
  it("places bars on the day grid", () => {
    expect(ganttBar({ id: "a", start_date: "2026-12-16", due_date: "2026-12-18" }, "2026-12-14", 10)).toMatchObject({ left: 20, width: 30, dated: true });
    expect(ganttBar({ id: "b", start_date: null, due_date: "2026-12-14" }, "2026-12-14", 10)).toMatchObject({ left: 0, width: 10 });
    expect(ganttBar({ id: "c", start_date: null, due_date: null }, "2026-12-14", 10).dated).toBe(false);
    expect(ganttBar({ id: "d", start_date: "2026-12-18", due_date: "2026-12-16" }, "2026-12-14", 10)).toMatchObject({ left: 20, width: 30 });
  });
  it("covers every date with whole weeks", () => {
    const r = ganttRange([{ start_date: "2026-12-20", due_date: "2027-01-10" }], ["2027-01-20"], "2026-12-17");
    expect(weekStart(r.from)).toBe(r.from);
    expect(r.from <= "2026-12-17").toBe(true);
    expect(r.to >= "2027-01-20").toBe(true);
    expect(daysBetween(r.from, r.to) % 7).toBe(6);
  });
});

describe("timesheet", () => {
  it("adds minutes per local day", () => {
    const d = new Date(2026, 11, 15, 10).toISOString();
    const m = minutesByDay([
      { started_at: d, minutes: 30 },
      { started_at: d, minutes: 45 },
    ]);
    expect(m.get("2026-12-15")).toBe(75);
  });
  it("computes progress", () => {
    expect(progress(0, 0)).toBe(0);
    expect(progress(1, 3)).toBe(33);
    expect(progress(3, 3)).toBe(100);
  });
});

describe("action errors", () => {
  it("prefers the form message, then the first field message", async () => {
    const { ApiError } = await import("@/lib/api");
    const { actionError } = await import("@/lib/form");
    expect(actionError(new Error("x"), "Failed.")).toBe("Failed.");
    const v = Object.assign(Object.create(ApiError.prototype), { code: "validation_failed", message: "validation failed", details: { status: "finish CLN-1 first" } });
    expect(actionError(v, "Failed.")).toBe("Finish CLN-1 first.");
  });
});
