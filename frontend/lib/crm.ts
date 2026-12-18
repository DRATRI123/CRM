import type { BadgeTone } from "@/components/ui/badge";

import type { Activity, LeadStatus, SegmentCriteria } from "./api";
import type { MessageKey } from "./i18n";

export const LEAD_STATUSES: LeadStatus[] = ["new", "contacted", "qualified", "unqualified", "lost", "converted"];
export const OPEN_STATUSES: LeadStatus[] = ["new", "contacted", "qualified"];
/** Statuses a person may set by hand (conversion has its own action). */
export const SETTABLE_STATUSES: LeadStatus[] = ["new", "contacted", "qualified", "unqualified", "lost"];

export const statusTone: Record<LeadStatus, BadgeTone> = {
  new: "info",
  contacted: "saffron",
  qualified: "accent",
  unqualified: "neutral",
  lost: "danger",
  converted: "success",
};

/** Score bands for the score meter: cold < 40 ≤ warm < 70 ≤ hot. */
export function scoreBand(score: number): "cold" | "warm" | "hot" {
  if (score >= 70) return "hot";
  if (score >= 40) return "warm";
  return "cold";
}

export const ENTRY_KINDS = ["note", "call", "meeting", "email"] as const;
export type EntryKind = (typeof ENTRY_KINDS)[number];

/** Build a query string, leaving out empty values. */
export function query(params: Record<string, string | number | null | undefined>): string {
  const qs = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== null && v !== "") qs.set(k, String(v));
  const s = qs.toString();
  return s ? `?${s}` : "";
}

/** Split free text typed into a tag box ("a, b; c") into clean, de-duplicated tags. */
export function parseTags(raw: string, existing: string[] = []): string[] {
  const out = [...existing];
  const seen = new Set(existing.map((t) => t.toLowerCase()));
  for (const part of raw.split(/[,;\n]/)) {
    const t = part.trim().slice(0, 40);
    if (t && !seen.has(t.toLowerCase())) {
      seen.add(t.toLowerCase());
      out.push(t);
    }
  }
  return out.slice(0, 20);
}

/** Pages to show in a compact pager: first, last, current ±1, with gaps as null. */
export function pageList(page: number, pages: number): (number | null)[] {
  if (pages <= 7) return Array.from({ length: pages }, (_, i) => i + 1);
  const want = new Set([1, pages, page - 1, page, page + 1].filter((p) => p >= 1 && p <= pages));
  const sorted = [...want].sort((a, b) => a - b);
  const out: (number | null)[] = [];
  sorted.forEach((p, i) => {
    if (i > 0 && p - sorted[i - 1]! > 1) out.push(null);
    out.push(p);
  });
  return out;
}

/** Translation key and variables describing a system timeline event. */
export function eventMessage(
  a: Activity,
  names: (userId: unknown) => string,
  statusLabel: (status: string) => string,
): { key: MessageKey; vars?: Record<string, string> } {
  const d = a.data ?? {};
  switch (a.event) {
    case "created":
      return {
        key: a.lead_id ? "crm.event.leadCreated" : a.opportunity_id ? "crm.event.opportunityCreated" : "crm.event.customerCreated",
      };
    case "stage_changed":
      return { key: "crm.event.stageChanged", vars: { from: String(d.from ?? ""), to: String(d.to ?? "") } };
    case "won":
      return { key: "crm.event.won" };
    case "lost":
      return d.reason ? { key: "crm.event.lostBecause", vars: { reason: String(d.reason) } } : { key: "crm.event.lost" };
    case "reopened":
      return { key: "crm.event.reopened", vars: { to: String(d.to ?? "") } };
    case "amount_changed":
      return { key: "crm.event.amountChanged", vars: { from: String(d.from ?? ""), to: String(d.to ?? "") } };
    case "quote_created":
    case "quote_sent":
    case "quote_accepted":
    case "quote_declined":
    case "quote_revised":
    case "order_created":
    case "order_fulfilled":
    case "order_cancelled":
      return { key: `crm.event.${a.event}` as MessageKey, vars: { number: String(d.number ?? "") } };
    case "message_sent":
      return {
        key: d.channel === "whatsapp" ? "crm.event.whatsappSent" : "crm.event.smsSent",
        vars: { to: String(d.to ?? "") },
      };
    case "created_from_lead":
      return { key: "crm.event.createdFromLead" };
    case "lead_merged":
      return { key: "crm.event.leadMerged" };
    case "converted":
      return { key: "crm.event.converted" };
    case "assigned":
      return { key: "crm.event.assigned", vars: { name: names(d.to) } };
    case "unassigned":
      return { key: "crm.event.unassigned" };
    case "status_changed":
      return { key: "crm.event.statusChanged", vars: { from: statusLabel(String(d.from ?? "")), to: statusLabel(String(d.to ?? "")) } };
    case "contact_added":
      return { key: "crm.event.contactAdded", vars: { name: String(d.name ?? "") } };
    case "contact_removed":
      return { key: "crm.event.contactRemoved", vars: { name: String(d.name ?? "") } };
    default:
      return { key: "crm.event.other" };
  }
}

/** Remove empty values so the API receives only real conditions. */
export function compactCriteria(c: SegmentCriteria): SegmentCriteria {
  const out: SegmentCriteria = {};
  if (c.kind) out.kind = c.kind;
  if (c.status) out.status = c.status;
  if (c.tags_any?.length) out.tags_any = c.tags_any;
  if (c.tags_all?.length) out.tags_all = c.tags_all;
  if (c.source_id) out.source_id = c.source_id;
  if (c.owner_user_id) out.owner_user_id = c.owner_user_id;
  if (c.city?.trim()) out.city = c.city.trim();
  if (c.created_after) out.created_after = c.created_after;
  if (c.inactive_days && c.inactive_days > 0) out.inactive_days = c.inactive_days;
  return out;
}

/** "2026-12-17T09:30" for a datetime-local input, in local time. */
export function toLocalInput(d: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}
