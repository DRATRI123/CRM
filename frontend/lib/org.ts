import type { Department, Member, Role } from "./api";

/** Mirrors the API's slug derivation so the preview matches what the server stores. */
export function slugify(name: string): string {
  let out = "";
  for (const ch of name.toLowerCase()) {
    if (/[a-z0-9]/.test(ch)) out += ch;
    else if (out && !out.endsWith("-")) out += "-";
  }
  return out.replace(/^-+|-+$/g, "").slice(0, 63).replace(/-+$/, "");
}

export function timeZones(): string[] {
  try {
    return Intl.supportedValuesOf("timeZone");
  } catch {
    return ["Asia/Kolkata", "UTC"];
  }
}

export type DepartmentNode = Department & { depth: number; children: DepartmentNode[] };

/**
 * Arrange departments as a depth-first list (parents before children, names
 * alphabetical). Departments whose parent is not visible become roots.
 */
export function departmentTree(departments: Department[]): DepartmentNode[] {
  const byId = new Map(departments.map((d) => [d.id, { ...d, depth: 0, children: [] as DepartmentNode[] }]));
  const roots: DepartmentNode[] = [];
  for (const node of byId.values()) {
    const parent = node.parent_id ? byId.get(node.parent_id) : undefined;
    if (parent) parent.children.push(node);
    else roots.push(node);
  }
  const out: DepartmentNode[] = [];
  const walk = (nodes: DepartmentNode[], depth: number) => {
    for (const n of [...nodes].sort((a, b) => a.name.localeCompare(b.name))) {
      n.depth = depth;
      out.push(n);
      walk(n.children, depth + 1);
    }
  };
  walk(roots, 0);
  return out;
}

/** Ids of `id` and every department below it (cannot become its parent). */
export function descendantIds(departments: Department[], id: string): Set<string> {
  const result = new Set([id]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const d of departments) {
      if (d.parent_id && result.has(d.parent_id) && !result.has(d.id)) {
        result.add(d.id);
        grew = true;
      }
    }
  }
  return result;
}

/** Membership ids that report (directly or not) to `id` — cannot become its manager. */
export function reportIds(members: Member[], id: string): Set<string> {
  const result = new Set([id]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const m of members) {
      if (m.reports_to_id && result.has(m.reports_to_id) && !result.has(m.id)) {
        result.add(m.id);
        grew = true;
      }
    }
  }
  return result;
}

/** Display label of a role, using the localised name for system roles. */
export function roleLabel(role: Pick<Role, "name" | "template_key">, t: (k: "role.admin" | "role.manager" | "role.employee") => string): string {
  switch (role.template_key) {
    case "admin":
      return t("role.admin");
    case "manager":
      return t("role.manager");
    case "employee":
      return t("role.employee");
    default:
      return role.name;
  }
}
