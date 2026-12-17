"use client";

import type { ReactNode } from "react";

import { Card } from "@/components/ui/card";
import { Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import type { LineInput } from "@/lib/api";
import { fieldMessage } from "@/lib/form";
import { useI18n } from "@/lib/i18n";

import { CustomerPicker, type PickedCustomer } from "./customer-picker";
import { LineEditor } from "./line-editor";

export type DocForm = {
  customer: PickedCustomer | null;
  date: string;
  /** valid_until for a quotation, delivery_date for an order */
  second: string;
  notes: string;
  terms: string;
  lines: LineInput[];
};

/** The editable form shared by quotations and orders. */
export function DocumentEditor({
  kind,
  form,
  onChange,
  currency,
  errors,
  customerLocked,
  dateLocked,
  footer,
}: {
  kind: "quotation" | "order";
  form: DocForm;
  onChange: (f: DocForm) => void;
  currency: string;
  errors: Record<string, string>;
  customerLocked?: boolean;
  dateLocked?: boolean;
  footer: ReactNode;
}) {
  const { t } = useI18n();
  const set = (patch: Partial<DocForm>) => onChange({ ...form, ...patch });
  const dateKey = kind === "quotation" ? "issue_date" : "order_date";
  const secondKey = kind === "quotation" ? "valid_until" : "delivery_date";
  const dateLabel = t(kind === "quotation" ? "sales.field.issueDate" : "sales.field.orderDate");
  const secondLabel = t(kind === "quotation" ? "sales.field.validUntil" : "sales.field.deliveryDate");
  return (
    <Card className="p-5 sm:p-6">
      <div className="grid gap-4 sm:grid-cols-3">
        <Field label={t("sales.field.customer")} htmlFor="doc-customer" error={fieldMessage(t("sales.field.customer"), errors.customer_id)} className="sm:col-span-3">
          <CustomerPicker id="doc-customer" value={form.customer} onChange={(c) => set({ customer: c })} invalid={!!errors.customer_id} disabled={customerLocked} />
        </Field>
        <Field label={dateLabel} htmlFor="doc-date" error={fieldMessage(dateLabel, errors[dateKey])}>
          <Input id="doc-date" type="date" value={form.date} onChange={(e) => set({ date: e.target.value })} disabled={dateLocked} required />
        </Field>
        <Field label={secondLabel} htmlFor="doc-second" error={fieldMessage(secondLabel, errors[secondKey])}>
          <Input id="doc-second" type="date" value={form.second} min={form.date || undefined} onChange={(e) => set({ second: e.target.value })} required={kind === "quotation"} />
        </Field>
        <Field label={t("sales.field.currency")} htmlFor="doc-currency">
          <Input id="doc-currency" value={currency} disabled />
        </Field>
      </div>
      <div className="mt-6">
        <h2 className="mb-2 text-[14px] font-semibold">{t("sales.doc.lines")}</h2>
        {errors.lines && <p className="mb-2 text-[12.5px] text-danger">{errors.lines}</p>}
        <LineEditor lines={form.lines} onChange={(lines) => set({ lines })} currency={currency} errors={errors} />
      </div>
      <div className="mt-6 grid gap-4 sm:grid-cols-2">
        <Field label={t("sales.field.notes")} htmlFor="doc-notes" hint={t("sales.doc.notesHint")}>
          <textarea
            id="doc-notes"
            rows={3}
            maxLength={4000}
            value={form.notes}
            onChange={(e) => set({ notes: e.target.value })}
            className="w-full rounded-md border border-border bg-surface-raised px-3 py-2 text-sm outline-none focus:border-accent focus:shadow-[0_0_0_3px_var(--ring)]"
          />
        </Field>
        {kind === "quotation" && (
          <Field label={t("sales.field.terms")} htmlFor="doc-terms" hint={t("sales.doc.termsHint")}>
            <textarea
              id="doc-terms"
              rows={3}
              maxLength={4000}
              value={form.terms}
              onChange={(e) => set({ terms: e.target.value })}
              className="w-full rounded-md border border-border bg-surface-raised px-3 py-2 text-sm outline-none focus:border-accent focus:shadow-[0_0_0_3px_var(--ring)]"
            />
          </Field>
        )}
      </div>
      <div className="mt-6 flex flex-wrap justify-end gap-2 border-t border-border pt-4">{footer}</div>
    </Card>
  );
}
