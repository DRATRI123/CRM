import type { Member, PermissionDef, RoleGrant, Scope } from "./api";
import { intlLocale, type Locale } from "./i18n";

export const SCOPES: Scope[] = ["own", "team", "department", "branch", "company"];

/** `YYYY-MM-DD` for a local date. */
export function isoDate(d: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/** Parse `YYYY-MM-DD` as a local date (no timezone shift). */
export function parseDate(s: string): Date {
  const [y = 1970, m = 1, d = 1] = s.split("-").map(Number);
  return new Date(y, m - 1, d);
}

/** First and last day of a month, as ISO dates. */
export function monthBounds(year: number, month: number): { from: string; to: string } {
  return { from: isoDate(new Date(year, month - 1, 1)), to: isoDate(new Date(year, month, 0)) };
}

/** `7h 05m` style duration. */
export function formatMinutes(min: number | null | undefined): string {
  if (min === null || min === undefined || min < 0) return "—";
  const h = Math.floor(min / 60);
  const m = Math.round(min % 60);
  return h ? `${h}h ${String(m).padStart(2, "0")}m` : `${m}m`;
}

/** Leave days: whole numbers plain, halves with one decimal. */
export function formatDays(n: number): string {
  return Number.isInteger(n) ? String(n) : n.toFixed(1);
}

/** Short weekday names starting Sunday (index = 0…6 as the API uses). */
export function weekdayNames(locale: Locale, style: "short" | "long" = "short"): string[] {
  const f = new Intl.DateTimeFormat(intlLocale[locale], { weekday: style });
  // 2023-01-01 was a Sunday.
  return Array.from({ length: 7 }, (_, i) => f.format(new Date(2023, 0, 1 + i)));
}

export function formatDate(locale: Locale, iso: string, opts: Intl.DateTimeFormatOptions = { dateStyle: "medium" }): string {
  return new Intl.DateTimeFormat(intlLocale[locale], opts).format(parseDate(iso));
}

export function formatTime(locale: Locale, iso: string | null): string {
  if (!iso) return "—";
  return new Intl.DateTimeFormat(intlLocale[locale], { hour: "2-digit", minute: "2-digit" }).format(new Date(iso));
}

/** "1 – 7 Mar 2027", or a single date. */
export function formatRange(locale: Locale, start: string, end: string): string {
  if (start === end) return formatDate(locale, start);
  const f = new Intl.DateTimeFormat(intlLocale[locale], { dateStyle: "medium" });
  return f.formatRange(parseDate(start), parseDate(end));
}

export function formatMoney(locale: Locale, amount: string, currency: string): string {
  try {
    return new Intl.NumberFormat(intlLocale[locale], { style: "currency", currency, maximumFractionDigits: 2 }).format(Number(amount));
  } catch {
    return `${currency} ${amount}`;
  }
}

export type PermissionGroup = { module: string; resources: { resource: string; permissions: PermissionDef[] }[] };

/** Catalog grouped by module, then resource, in catalog order. */
export function groupPermissions(catalog: PermissionDef[]): PermissionGroup[] {
  const groups: PermissionGroup[] = [];
  for (const p of catalog) {
    let g = groups.find((x) => x.module === p.module);
    if (!g) groups.push((g = { module: p.module, resources: [] }));
    let r = g.resources.find((x) => x.resource === p.resource);
    if (!r) g.resources.push((r = { resource: p.resource, permissions: [] }));
    r.permissions.push(p);
  }
  return groups;
}

/** Set, change or remove (scope = null) one permission in a grant list. */
export function setGrant(grants: RoleGrant[], key: string, scope: Scope | null): RoleGrant[] {
  const rest = grants.filter((g) => g.key !== key);
  return scope ? [...rest, { key, scope }].sort((a, b) => a.key.localeCompare(b.key)) : rest;
}

/** Highest scope the caller holds for a permission (owners: company), or null. */
export function maxScope(scopes: Scope[] | undefined, isOwner: boolean): Scope | null {
  if (isOwner) return "company";
  if (!scopes?.length) return null;
  return scopes.reduce((a, b) => (SCOPES.indexOf(b) > SCOPES.indexOf(a) ? b : a));
}

export type ChartNode = { member: Member; reports: ChartNode[] };

/**
 * Reporting tree. People whose manager is not visible (or who have none)
 * become roots; cycles cannot occur (the API rejects them) but are guarded.
 */
export function orgChart(members: Member[]): ChartNode[] {
  const byId = new Map(members.map((m) => [m.id, m]));
  const children = new Map<string, Member[]>();
  const roots: Member[] = [];
  for (const m of members) {
    if (m.reports_to_id && byId.has(m.reports_to_id) && m.reports_to_id !== m.id) {
      const list = children.get(m.reports_to_id) ?? [];
      list.push(m);
      children.set(m.reports_to_id, list);
    } else roots.push(m);
  }
  const seen = new Set<string>();
  const build = (m: Member): ChartNode => {
    seen.add(m.id);
    const kids = (children.get(m.id) ?? []).filter((k) => !seen.has(k.id));
    return { member: m, reports: kids.sort(byOwnerThenName).map(build) };
  };
  return roots.sort(byOwnerThenName).map(build);
}

function byOwnerThenName(a: Member, b: Member): number {
  return Number(b.is_owner) - Number(a.is_owner) || a.full_name.localeCompare(b.full_name);
}

/** Total people in a subtree (excluding its root). */
export function teamSize(n: ChartNode): number {
  return n.reports.reduce((s, r) => s + 1 + teamSize(r), 0);
}
