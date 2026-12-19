import { describe, expect, it } from "vitest";

import type { AuditEntry, Department, Member, MembershipSummary } from "@/lib/api";
import { auditLabel, auditSubject, changedFields } from "@/lib/audit";
import { monogram, pickActive } from "@/lib/company";
import { visibleNavigation } from "@/lib/navigation";
import { departmentTree, descendantIds, reportIds, roleLabel, slugify } from "@/lib/org";

const dept = (id: string, name: string, parent_id: string | null = null): Department => ({
  id,
  name,
  code: name.toUpperCase(),
  branch_id: null,
  branch_name: null,
  parent_id,
  member_count: 0,
  created_at: "",
  version: 1,
});

const member = (id: string, reports_to_id: string | null = null) => ({ id, reports_to_id }) as Member;

describe("slugify", () => {
  it("matches the API's derivation", () => {
    expect(slugify("Shree Ayurveda Pvt. Ltd.")).toBe("shree-ayurveda-pvt-ltd");
    expect(slugify("  --Ācme  & Sons-- ")).toBe("cme-sons");
    expect(slugify("શ્રી")).toBe("");
    expect(slugify("a".repeat(100)).length).toBeLessThanOrEqual(63);
  });
});

describe("department tree", () => {
  const list = [dept("ops", "Operations"), dept("wh", "Warehouse", "ops"), dept("acc", "Accounts"), dept("cold", "Cold store", "wh")];

  it("orders parents before children, alphabetically, with depth", () => {
    expect(departmentTree(list).map((d) => [d.id, d.depth])).toEqual([
      ["acc", 0],
      ["ops", 0],
      ["wh", 1],
      ["cold", 2],
    ]);
  });

  it("treats departments with an invisible parent as roots", () => {
    expect(departmentTree([dept("wh", "Warehouse", "hidden")]).map((d) => d.depth)).toEqual([0]);
  });

  it("knows which departments cannot become a parent", () => {
    expect([...descendantIds(list, "ops")].sort()).toEqual(["cold", "ops", "wh"]);
    expect([...descendantIds(list, "acc")]).toEqual(["acc"]);
  });
});

describe("reporting lines", () => {
  it("excludes the person and everyone below them as a manager", () => {
    const people = [member("ceo"), member("cto", "ceo"), member("dev", "cto"), member("cfo", "ceo")];
    expect([...reportIds(people, "cto")].sort()).toEqual(["cto", "dev"]);
    expect([...reportIds(people, "ceo")].sort()).toEqual(["ceo", "cfo", "cto", "dev"]);
  });
});

describe("company helpers", () => {
  const cos = [
    { company_id: "a", company_name: "Alpha" },
    { company_id: "b", company_name: "Beta" },
  ] as MembershipSummary[];

  it("restores the remembered company only if still a member", () => {
    expect(pickActive(cos, "b")?.company_id).toBe("b");
    expect(pickActive(cos, "gone")?.company_id).toBe("a");
    expect(pickActive([], "a")).toBeNull();
  });

  it("builds monograms", () => {
    expect(monogram("Shree Ayurveda")).toBe("SA");
    expect(monogram("ledger")).toBe("LE");
    expect(monogram("")).toBe("?");
  });

  it("localises system role names only", () => {
    const t = (k: string) => `T:${k}`;
    expect(roleLabel({ name: "Administrator", template_key: "admin" }, t)).toBe("T:role.admin");
    expect(roleLabel({ name: "Store keeper", template_key: null }, t)).toBe("Store keeper");
  });
});

describe("navigation", () => {
  it("hides items the caller lacks permission for and drops empty sections", () => {
    const none = visibleNavigation(() => false);
    expect(none.some((s) => s.label === "nav.section.organisation")).toBe(false);
    expect(none.flatMap((s) => s.items.map((i) => i.href))).toContain("/account");
    const some = visibleNavigation((p) => p === "company.branches.view");
    const org = some.find((s) => s.label === "nav.section.organisation");
    expect(org?.items.map((i) => i.href)).toEqual(["/organisation/branches"]);
  });

  it("shows Server setup only to the server administrator, whatever company permissions say", () => {
    const hrefs = (admin: boolean) => visibleNavigation(() => true, admin).flatMap((s) => s.items.map((i) => i.href));
    expect(hrefs(false)).not.toContain("/setup");
    expect(hrefs(true)).toContain("/setup");
  });
});

describe("audit helpers", () => {
  const entry = (action: string, changes: Record<string, unknown>) => ({ action, changes }) as AuditEntry;

  it("labels known actions and falls back for unknown ones", () => {
    expect(auditLabel("company.branch.created")).toBe("audit.company.branch.created");
    expect(auditLabel("crm.lead.created")).toBeUndefined();
  });

  it("derives a subject and the changed fields", () => {
    expect(auditSubject(entry("company.branch.created", { name: "Surat", code: "SRT" }))).toBe("Surat (SRT)");
    expect(auditSubject(entry("company.invitation.created", { email: "a@b.in" }))).toBe("a@b.in");
    expect(changedFields(entry("company.branch.updated", { name: { from: "A", to: "B" }, note: "x" }))).toEqual(["name"]);
  });
});
