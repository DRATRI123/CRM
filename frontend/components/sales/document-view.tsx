"use client";

import type { ReactNode } from "react";

import { Card } from "@/components/ui/card";
import type { BillTo, Line } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { useI18n } from "@/lib/i18n";

import { LineTable, TotalsBlock } from "./line-editor";

/**
 * A quotation or sales order as the customer sees it; this is the only part
 * of the page that prints.
 */
export function DocumentView({
  kind,
  number,
  status,
  dates,
  billTo,
  lines,
  currency,
  totals,
  notes,
  terms,
}: {
  kind: "quotation" | "order";
  number: string;
  status?: ReactNode;
  dates: { label: string; value: string }[];
  billTo: BillTo;
  lines: Line[];
  currency: string;
  totals: { subtotal: string; discount_total: string; tax_total: string; total: string };
  notes: string | null;
  terms?: string | null;
}) {
  const { t } = useI18n();
  const { active } = useCompany();
  const a = billTo.address?.address;
  const address = a ? [a.line1, a.line2, [a.city, a.state, a.postal_code].filter(Boolean).join(" "), a.country].filter(Boolean) : [];
  return (
    <Card className="p-6 sm:p-8 print:border-0 print:p-0 print:shadow-none" id="printable">
      <div className="flex flex-col gap-6 sm:flex-row sm:items-start sm:justify-between">
        <div>
          <p className="text-[12px] font-medium tracking-wider text-ink-subtle uppercase">{active?.company_name}</p>
          <h2 className="mt-1 text-[22px] font-semibold tracking-tight">{t(kind === "quotation" ? "sales.doc.quotation" : "sales.doc.order")}</h2>
          <p className="mt-0.5 font-mono text-[14px] text-ink-muted">{number}</p>
          {status && <div className="mt-2 print:hidden">{status}</div>}
        </div>
        <dl className="grid grid-cols-[auto_auto] gap-x-6 gap-y-1 text-[13px] sm:text-right">
          {dates.map((d) => (
            <div key={d.label} className="contents">
              <dt className="text-ink-subtle">{d.label}</dt>
              <dd className="font-medium">{d.value}</dd>
            </div>
          ))}
        </dl>
      </div>
      <div className="mt-6 rounded-md bg-surface-sunken/60 p-4 text-[13px] print:bg-transparent print:p-0">
        <p className="text-[11.5px] font-medium tracking-wider text-ink-subtle uppercase">{t("sales.doc.billTo")}</p>
        <p className="mt-1 text-[14px] font-semibold">{billTo.name}</p>
        {address.map((l) => (
          <p key={l} className="text-ink-muted">
            {l}
          </p>
        ))}
        {billTo.tax_id && <p className="mt-1 text-ink-muted">{t("sales.doc.taxId", { id: billTo.tax_id })}</p>}
        {(billTo.email || billTo.phone) && <p className="text-ink-muted">{[billTo.email, billTo.phone].filter(Boolean).join(" · ")}</p>}
      </div>
      <div className="mt-6">
        {lines.length ? <LineTable lines={lines} currency={currency} /> : <p className="py-6 text-center text-[13px] text-ink-subtle">{t("sales.doc.noLines")}</p>}
      </div>
      <div className="mt-4 flex justify-end">
        <TotalsBlock currency={currency} totals={{ subtotal: totals.subtotal, discount: totals.discount_total, tax: totals.tax_total, total: totals.total }} />
      </div>
      {(notes || terms) && (
        <div className="mt-6 grid gap-4 border-t border-border pt-4 text-[13px] sm:grid-cols-2">
          {notes && (
            <div>
              <p className="text-[11.5px] font-medium tracking-wider text-ink-subtle uppercase">{t("sales.field.notes")}</p>
              <p className="mt-1 whitespace-pre-wrap text-ink-muted">{notes}</p>
            </div>
          )}
          {terms && (
            <div>
              <p className="text-[11.5px] font-medium tracking-wider text-ink-subtle uppercase">{t("sales.field.terms")}</p>
              <p className="mt-1 whitespace-pre-wrap text-ink-muted">{terms}</p>
            </div>
          )}
        </div>
      )}
    </Card>
  );
}
