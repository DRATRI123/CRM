import type { BadgeTone } from "@/components/ui/badge";

import type { LineInput, OrderStatus, Quotation, QuotationStatus, StageKind } from "./api";

export const stageTone: Record<StageKind, BadgeTone> = { open: "info", won: "success", lost: "danger" };

/** Quotation status, with sent-and-past-validity shown as expired. */
export function quoteState(q: Pick<Quotation, "status" | "expired">): QuotationStatus | "expired" {
  return q.expired ? "expired" : q.status;
}
export const quoteTone: Record<QuotationStatus | "expired", BadgeTone> = {
  draft: "neutral",
  sent: "info",
  accepted: "success",
  declined: "danger",
  expired: "warning",
};
export const orderTone: Record<OrderStatus, BadgeTone> = { confirmed: "info", fulfilled: "success", cancelled: "danger" };

// ---------------------------------------------------------------------------
// Exact line arithmetic, mirroring the server (PostgreSQL numeric, rounding
// half away from zero to 2 places). Values are BigInt in fixed scales so the
// preview a user sees equals what is saved.
// ---------------------------------------------------------------------------

/** Parse a non-negative decimal with at most `scale` decimals into an integer of that scale. */
export function toFixedInt(raw: string, scale: number): bigint | null {
  const s = raw.trim().replace(/,/g, "");
  if (!s) return null;
  const m = /^(\d{1,12})(?:\.(\d*))?$/.exec(s);
  if (!m) return null;
  const frac = m[2] ?? "";
  if (frac.length > scale) return null;
  return BigInt(m[1]! + frac.padEnd(scale, "0"));
}

/** Divide and round half up (values are non-negative). */
function divRound(n: bigint, d: bigint): bigint {
  return (n * 2n + d) / (2n * d);
}

/** Format an integer in hundredths as a decimal string ("1234.50"). */
export function centsToString(c: bigint): string {
  const neg = c < 0n;
  const a = neg ? -c : c;
  const s = a.toString().padStart(3, "0");
  return `${neg ? "-" : ""}${s.slice(0, -2)}.${s.slice(-2)}`;
}

export type LineMath = { gross: bigint; net: bigint; tax: bigint };

/** Amounts of one line in hundredths, or null while the line is incomplete or invalid. */
export function lineMath(l: LineInput): LineMath | null {
  const q = toFixedInt(l.quantity, 3); // thousandths
  const p = toFixedInt(l.unit_price, 2); // hundredths
  const d = toFixedInt(l.discount_pct || "0", 2); // hundredths of a percent
  const t = toFixedInt(l.tax_pct || "0", 2);
  if (q === null || p === null || d === null || t === null || q === 0n || d > 10000n || t > 10000n) return null;
  const gross = divRound(q * p, 1000n);
  const net = divRound(gross * (10000n - d), 10000n);
  const tax = divRound(net * t, 10000n);
  return { gross, net, tax };
}

export type Totals = { subtotal: string; discount: string; tax: string; total: string; complete: boolean };

export function documentTotals(lines: LineInput[]): Totals {
  let gross = 0n;
  let net = 0n;
  let tax = 0n;
  let complete = true;
  for (const l of lines) {
    const m = lineMath(l);
    if (!m) {
      complete = false;
      continue;
    }
    gross += m.gross;
    net += m.net;
    tax += m.tax;
  }
  return {
    subtotal: centsToString(gross),
    discount: centsToString(gross - net),
    tax: centsToString(tax),
    total: centsToString(net + tax),
    complete,
  };
}

export const emptyLine = (): LineInput => ({ description: "", quantity: "1", unit: "", unit_price: "", discount_pct: "", tax_pct: "" });

/** Lines as editable inputs (trailing zeros trimmed for readability). */
export function toInputs(lines: { description: string; quantity: string; unit: string | null; unit_price: string; discount_pct: string; tax_pct: string }[]): LineInput[] {
  const trim = (v: string) => (v.includes(".") ? v.replace(/\.?0+$/, "") : v);
  return lines.map((l) => ({
    description: l.description,
    quantity: trim(l.quantity),
    unit: l.unit ?? "",
    unit_price: l.unit_price,
    discount_pct: trim(l.discount_pct) === "0" ? "" : trim(l.discount_pct),
    tax_pct: trim(l.tax_pct) === "0" ? "" : trim(l.tax_pct),
  }));
}

/** ISO date (yyyy-mm-dd) of a local Date. */
export function isoDate(d: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/** First and last day of the month containing `d`, as ISO dates. */
export function monthRange(d: Date): { from: string; to: string } {
  return { from: isoDate(new Date(d.getFullYear(), d.getMonth(), 1)), to: isoDate(new Date(d.getFullYear(), d.getMonth() + 1, 0)) };
}

/** Is an ISO date before today (local)? */
export function isPast(iso: string | null, today = new Date()): boolean {
  return !!iso && iso < isoDate(today);
}

/**
 * Where a dropped card lands: the id of the card it should follow in the
 * target column (null = top), given the column's ids without the moving card.
 */
export function afterIdFor(columnIds: string[], index: number): string | null {
  if (index <= 0) return null;
  return columnIds[Math.min(index, columnIds.length) - 1] ?? null;
}
