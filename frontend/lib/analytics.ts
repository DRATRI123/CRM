import type { AnalyticsPoint, MeasureKind, RangePreset, SourceInfo, Spec, Viz } from "./api";
import type { Locale, MessageKey } from "./i18n";
import { intlLocale } from "./i18n";

export const PRESETS: RangePreset[] = [
  "today",
  "yesterday",
  "last_7_days",
  "last_30_days",
  "last_90_days",
  "this_week",
  "this_month",
  "last_month",
  "this_quarter",
  "last_quarter",
  "this_year",
  "last_year",
  "last_12_months",
  "next_30_days",
  "all_time",
  "custom",
];
export const GRAINS = ["day", "week", "month", "quarter"] as const;
export type Grain = (typeof GRAINS)[number];
export const VIZ: Viz[] = ["kpi", "line", "column", "bar", "donut", "funnel", "table", "forecast"];
export const WIDTHS = [3, 4, 6, 8, 12] as const;

export const isGrain = (g: string | null | undefined): g is Grain => !!g && (GRAINS as readonly string[]).includes(g);

/** Mirrors the API's rule for which chart suits which grouping. */
export function fitsViz(viz: Viz, groupBy: string | null | undefined, kind: MeasureKind | undefined): boolean {
  const time = isGrain(groupBy);
  const dim = !!groupBy && !time;
  switch (viz) {
    case "kpi":
      return !dim;
    case "line":
      return time;
    case "column":
      return time || dim;
    case "bar":
    case "donut":
    case "funnel":
      return dim;
    case "table":
      return true;
    case "forecast":
      return groupBy === "month" && kind !== "percent" && kind !== undefined;
  }
}

/** A sensible grouping when the chart type changes. */
export function groupingFor(viz: Viz, current: string | null | undefined, source: SourceInfo | undefined): string | null {
  const kind = source?.measures[0]?.kind;
  if (fitsViz(viz, current, kind)) return current ?? null;
  if (viz === "kpi") return null;
  if (viz === "line" || viz === "forecast") return "month";
  if (viz === "column" || viz === "table") return current ?? "month";
  return source?.dims[0]?.key ?? null;
}

export function defaultSpec(source: SourceInfo): Spec {
  return { source: source.key, measure: "count", date_field: null, range: { preset: "last_30_days" }, group_by: null, filters: [], limit: null, compare: true };
}

export function num(v: string | null | undefined): number | null {
  if (v === null || v === undefined || v === "") return null;
  const n = Number(v);
  return Number.isFinite(n) ? n : null;
}

/** Display a measure value in the reader's locale. */
export function formatValue(locale: Locale, value: string | number | null | undefined, kind: MeasureKind, currency: string | null, compact = false): string {
  const n = typeof value === "number" ? value : num(value);
  if (n === null) return "—";
  const loc = intlLocale[locale];
  const notation = compact && Math.abs(n) >= 10000 ? "compact" : "standard";
  try {
    if (kind === "money" && currency) {
      return new Intl.NumberFormat(loc, { style: "currency", currency, notation, maximumFractionDigits: compact ? 1 : 2 }).format(n);
    }
    if (kind === "percent") return `${new Intl.NumberFormat(loc, { maximumFractionDigits: 1 }).format(n)}%`;
    return new Intl.NumberFormat(loc, { notation, maximumFractionDigits: kind === "count" ? 0 : kind === "money" ? 2 : 1 }).format(n);
  } catch {
    return String(n);
  }
}

/** Change against the previous period: null when not comparable. */
export function delta(total: string | null, previous: string | null, kind: MeasureKind): { change: number; points: boolean } | null {
  const a = num(total);
  const b = num(previous);
  if (a === null || b === null) return null;
  // Rates change in percentage points; amounts in percent of the previous value.
  if (kind === "percent") return { change: Math.round((a - b) * 10) / 10, points: true };
  if (b === 0) return a === 0 ? { change: 0, points: false } : null;
  return { change: Math.round(((a - b) / Math.abs(b)) * 1000) / 10, points: false };
}

function parseDay(iso: string): Date {
  const [y = 1970, m = 1, d = 1] = iso.split("-").map(Number);
  return new Date(Date.UTC(y, m - 1, d));
}

/** Label of a time bucket at its grain. */
export function timeLabel(locale: Locale, iso: string, grain: Grain, short = false): string {
  const d = parseDay(iso);
  const loc = intlLocale[locale];
  const f = (o: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(loc, { ...o, timeZone: "UTC" }).format(d);
  switch (grain) {
    case "day":
      return f({ day: "numeric", month: "short" });
    case "week":
      return f({ day: "numeric", month: "short" });
    case "month":
      return short ? f({ month: "short" }) : f({ month: "short", year: "numeric" });
    case "quarter":
      return `Q${Math.floor(d.getUTCMonth() / 3) + 1} ${d.getUTCFullYear()}`;
  }
}

/** Values the API returns as raw keys get translated labels. */
export const ENUM_LABELS: Record<string, MessageKey> = {
  new: "an.v.new",
  contacted: "an.v.contacted",
  qualified: "an.v.qualified",
  unqualified: "an.v.unqualified",
  lost: "an.v.lost",
  converted: "an.v.converted",
  active: "an.v.active",
  inactive: "an.v.inactive",
  individual: "an.v.individual",
  business: "an.v.business",
  open: "an.v.open",
  won: "an.v.won",
  draft: "an.v.draft",
  sent: "an.v.sent",
  accepted: "an.v.accepted",
  declined: "an.v.declined",
  confirmed: "an.v.confirmed",
  fulfilled: "an.v.fulfilled",
  cancelled: "an.v.cancelled",
  todo: "an.v.todo",
  in_progress: "an.v.in_progress",
  review: "an.v.review",
  done: "an.v.done",
  pending: "an.v.pending",
  approved: "an.v.approved",
  rejected: "an.v.rejected",
  urgent: "an.v.urgent",
  high: "an.v.high",
  medium: "an.v.medium",
  low: "an.v.low",
  overdue: "an.v.overdue",
  today: "an.v.today",
  this_week: "an.v.this_week",
  later: "an.v.later",
  no_date: "an.v.no_date",
};

/** Human label of a bucket. */
export function pointLabel(p: AnalyticsPoint, groupBy: string | null, locale: Locale, t: (k: MessageKey) => string, short = false): string {
  if (isGrain(groupBy) && p.key) return timeLabel(locale, p.key, groupBy, short);
  if (p.key === null) return t("an.none");
  if (p.label) return p.label;
  const k = ENUM_LABELS[p.key];
  return k ? t(k) : p.key;
}

/** Where a drilled record opens. */
export function recordHref(record: string, id: string): string | null {
  const base: Record<string, string> = {
    lead: "/crm/lead",
    customer: "/crm/customer",
    opportunity: "/sales/opportunity",
    quotation: "/sales/quote",
    order: "/sales/order",
    task: "/work/task",
  };
  if (record === "leave") return "/hr/leave";
  return base[record] ? `${base[record]}?id=${id}` : null;
}

/** "Nice" axis ticks covering [0, max]. */
export function niceTicks(min: number, max: number, count = 4): number[] {
  const lo = Math.min(0, min);
  const hi = max <= lo ? lo + 1 : max;
  const raw = (hi - lo) / count;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * mag).find((s) => s >= raw) ?? raw;
  const start = Math.floor(lo / step) * step;
  const ticks: number[] = [];
  for (let v = start; v <= hi + step * 0.001; v += step) ticks.push(Math.round(v * 1e6) / 1e6);
  const last = ticks[ticks.length - 1] ?? start;
  if (last < hi) ticks.push(last + step);
  return ticks;
}

/** Message keys for catalog vocabulary (falls back to the raw key). */
export function catalogLabel(t: (k: MessageKey) => string, kind: "source" | "measure" | "dim" | "date" | "range" | "viz" | "grain", key: string): string {
  const prefix = { source: "an.source.", measure: "an.measure.", dim: "an.dim.", date: "an.date.", range: "an.range.", viz: "an.viz.", grain: "an.grain." }[kind];
  const k = `${prefix}${key}` as MessageKey;
  const v = t(k);
  return v === k ? key : v;
}

/** Save a downloaded file. */
export function saveBlob(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** A spec with the dashboard's temporary range applied. */
export function withRange(spec: Spec, preset: RangePreset | null): Spec {
  if (!preset) return spec;
  return { ...spec, range: { preset } };
}
