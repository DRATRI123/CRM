import { describe, expect, it } from "vitest";

import type { Member, PermissionDef } from "@/lib/api";
import { formatDays, formatMinutes, groupPermissions, isoDate, maxScope, monthBounds, orgChart, parseDate, setGrant, teamSize, weekdayNames } from "@/lib/hr";
import { visibleNavigation } from "@/lib/navigation";

const member = (id: string, full_name: string, reports_to_id: string | null = null, is_owner = false): Member => ({
  id,
  user_id: `u-${id}`,
  full_name,
  display_name: null,
  email: `${id}@example.test`,
  avatar_url: null,
  status: "active",
  is_owner,
  job_title: null,
  employee_code: null,
  branch_id: null,
  branch_name: null,
  department_id: null,
  department_name: null,
  reports_to_id,
  reports_to_name: null,
  joined_on: null,
  roles: [],
  version: 1,
});

const perm = (key: string): PermissionDef => {
  const [module = "", resource = "", action = ""] = key.split(".");
  return { key, module, resource, action, description: key, is_sensitive: false };
};

describe("dates and durations", () => {
  it("round-trips local ISO dates without timezone drift", () => {
    expect(isoDate(parseDate("2027-03-01"))).toBe("2027-03-01");
    expect(monthBounds(2027, 2)).toEqual({ from: "2027-02-01", to: "2027-02-28" });
    expect(monthBounds(2028, 2).to).toBe("2028-02-29");
    expect(monthBounds(2026, 12)).toEqual({ from: "2026-12-01", to: "2026-12-31" });
  });

  it("formats minutes and leave days", () => {
    expect(formatMinutes(485)).toBe("8h 05m");
    expect(formatMinutes(42)).toBe("42m");
    expect(formatMinutes(null)).toBe("—");
    expect(formatDays(5)).toBe("5");
    expect(formatDays(0.5)).toBe("0.5");
  });

  it("names weekdays starting on Sunday", () => {
    const days = weekdayNames("en", "long");
    expect(days[0]).toBe("Sunday");
    expect(days[6]).toBe("Saturday");
  });
});

describe("role editor helpers", () => {
  it("groups the catalog by module and resource in order", () => {
    const g = groupPermissions(["company.members.view", "company.members.edit", "hr.leave.view", "company.roles.view"].map(perm));
    expect(g.map((x) => x.module)).toEqual(["company", "hr"]);
    expect(g[0]!.resources.map((r) => r.resource)).toEqual(["members", "roles"]);
    expect(g[0]!.resources[0]!.permissions).toHaveLength(2);
  });

  it("sets, changes and removes grants", () => {
    let g = setGrant([], "hr.leave.view", "team");
    g = setGrant(g, "company.members.view", "company");
    expect(g.map((x) => x.key)).toEqual(["company.members.view", "hr.leave.view"]);
    g = setGrant(g, "hr.leave.view", "own");
    expect(g.find((x) => x.key === "hr.leave.view")!.scope).toBe("own");
    expect(setGrant(g, "hr.leave.view", null)).toHaveLength(1);
  });

  it("finds the broadest scope held", () => {
    expect(maxScope(["own", "branch", "team"], false)).toBe("branch");
    expect(maxScope(undefined, false)).toBeNull();
    expect(maxScope([], true)).toBe("company");
  });
});

describe("org chart", () => {
  it("nests reports under managers and counts team size", () => {
    const tree = orgChart([
      member("e1", "Ravi", "m1"),
      member("m1", "Meera", "o1"),
      member("o1", "Priya", null, true),
      member("e2", "Anil", "m1"),
      member("x", "Loner", "missing"),
    ]);
    expect(tree.map((n) => n.member.full_name)).toEqual(["Priya", "Loner"]);
    expect(tree[0]!.reports[0]!.reports.map((n) => n.member.full_name)).toEqual(["Anil", "Ravi"]);
    expect(teamSize(tree[0]!)).toBe(3);
  });
});

describe("navigation", () => {
  it("shows self-service HR pages to everyone and the org chart only with member access", () => {
    const hrefs = visibleNavigation(() => false).flatMap((s) => s.items.map((i) => i.href));
    expect(hrefs).toContain("/hr/attendance");
    expect(hrefs).toContain("/hr/leave");
    expect(hrefs).not.toContain("/organisation/chart");
  });
});
