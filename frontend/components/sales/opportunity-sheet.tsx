"use client";

import { useState, type FormEvent } from "react";

import { CustomFieldsSection, useCustomForm, useEntityFields } from "@/components/custom/entity-fields";
import { OwnerSelect } from "@/components/crm/owner-select";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { Member, Opportunity, Pipeline } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";

import { CustomerPicker, type PickedCustomer } from "./customer-picker";

type Form = {
  title: string;
  customer: PickedCustomer | null;
  stage_id: string;
  amount: string;
  expected_close_date: string;
  description: string;
  owner_user_id: string;
};

/** Create an opportunity (optionally pre-filled), or edit one. */
export function OpportunitySheet({
  open,
  opportunity,
  onClose,
  onSaved,
  pipelines,
  members,
  preset,
}: {
  open: boolean;
  opportunity: Opportunity | null;
  onClose: () => void;
  onSaved: (o: Opportunity) => void;
  pipelines: Pipeline[];
  members: Member[];
  preset?: { stage_id?: string; customer?: PickedCustomer; lead_id?: string; title?: string; amount?: string };
}) {
  const { t } = useI18n();
  const { me } = useAuth();
  const { api, can } = useCompany();
  const myId = me?.user.id ?? "";
  const initial = (): Form => ({
    title: opportunity?.title ?? preset?.title ?? "",
    customer: opportunity?.customer_id
      ? { id: opportunity.customer_id, name: opportunity.customer_name ?? "" }
      : (preset?.customer ?? null),
    stage_id: opportunity?.stage_id ?? preset?.stage_id ?? "",
    amount: opportunity?.amount ?? preset?.amount ?? "",
    expected_close_date: opportunity?.expected_close_date ?? "",
    description: opportunity?.description ?? "",
    owner_user_id: myId,
  });
  const [form, setForm] = useState<Form>(initial);
  const [key, setKey] = useState<string>();
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const fieldsDef = useEntityFields("opportunity");
  const custom = useCustomForm(fieldsDef);
  const k = open ? (opportunity ? `${opportunity.id}:${opportunity.version}` : `new:${preset?.stage_id ?? ""}:${preset?.customer?.id ?? ""}`) : undefined;
  if (k !== key) {
    setKey(k);
    custom.reset(opportunity ?? null);
    setForm(initial());
    setErrors({ fields: {} });
  }
  const set = <F extends keyof Form>(f: F, v: Form[F]) => setForm((x) => ({ ...x, [f]: v }));
  const err = (f: string, label: string) => fieldMessage(label, errors.fields[f]);
  const canAssign = !opportunity && can("sales.opportunities.assign") && members.length > 0;
  const openStages = pipelines.filter((p) => p.is_active).flatMap((p) => p.stages.filter((s) => s.kind === "open").map((s) => ({ p, s })));

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const saved = opportunity
        ? await api<Opportunity>(`/api/v1/opportunities/${opportunity.id}`, {
            method: "PATCH",
            body: {
              version: opportunity.version,
              title: form.title,
              customer_id: form.customer?.id ?? null,
              amount: form.amount || "0",
              expected_close_date: form.expected_close_date || null,
              description: form.description,
              custom: custom.patch(),
            },
          })
        : await api<Opportunity>("/api/v1/opportunities", {
            method: "POST",
            body: {
              title: form.title,
              customer_id: form.customer?.id,
              lead_id: preset?.lead_id,
              stage_id: form.stage_id || undefined,
              amount: form.amount,
              expected_close_date: form.expected_close_date || undefined,
              description: form.description,
              owner_user_id: canAssign ? form.owner_user_id : undefined,
              custom: custom.patch(),
            },
          });
      onSaved(saved);
      onClose();
    } catch (ex) {
      setErrors(toFormErrors(ex));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={onClose}
      side
      title={opportunity ? t("sales.opp.edit") : t("sales.opp.new")}
      description={opportunity ? undefined : t("sales.opp.newHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="opp-form" variant="primary" loading={busy}>
            {opportunity ? t("common.save") : t("sales.opp.create")}
          </Button>
        </>
      }
    >
      <form id="opp-form" onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-2">
        {errors.form && (
          <div className="sm:col-span-2">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        <Field label={t("sales.field.title")} htmlFor="o-title" error={err("title", t("sales.field.title"))} className="sm:col-span-2">
          <Input id="o-title" value={form.title} onChange={(e) => set("title", e.target.value)} autoFocus autoComplete="off" invalid={!!errors.fields.title} />
        </Field>
        <Field label={t("sales.field.customer")} htmlFor="o-customer" error={err("customer_id", t("sales.field.customer"))} hint={t("sales.field.customerHint")} className="sm:col-span-2">
          <CustomerPicker id="o-customer" value={form.customer} onChange={(c) => set("customer", c)} invalid={!!errors.fields.customer_id} />
        </Field>
        {!opportunity && (
          <Field label={t("sales.field.stage")} htmlFor="o-stage" error={err("stage_id", t("sales.field.stage"))} className="sm:col-span-2">
            <Select id="o-stage" value={form.stage_id} onChange={(e) => set("stage_id", e.target.value)}>
              <option value="">{t("sales.field.stageDefault")}</option>
              {openStages.map(({ p, s }) => (
                <option key={s.id} value={s.id}>
                  {pipelines.length > 1 ? `${p.name} · ` : ""}
                  {s.name} ({s.probability}%)
                </option>
              ))}
            </Select>
          </Field>
        )}
        <Field label={t("sales.field.amount")} htmlFor="o-amount" error={err("amount", t("sales.field.amount"))} hint={t("crm.field.valueHint")}>
          <Input id="o-amount" inputMode="decimal" value={form.amount} onChange={(e) => set("amount", e.target.value)} className="font-mono tabular-nums" invalid={!!errors.fields.amount} />
        </Field>
        <Field label={t("sales.field.closeDate")} htmlFor="o-close" error={err("expected_close_date", t("sales.field.closeDate"))}>
          <Input id="o-close" type="date" value={form.expected_close_date} onChange={(e) => set("expected_close_date", e.target.value)} />
        </Field>
        {canAssign && (
          <Field label={t("crm.field.owner")} htmlFor="o-owner" className="sm:col-span-2">
            <OwnerSelect id="o-owner" value={form.owner_user_id} onChange={(v) => set("owner_user_id", v)} members={members} />
          </Field>
        )}
        <Field label={t("sales.field.description")} htmlFor="o-desc" error={err("description", t("sales.field.description"))} className="sm:col-span-2">
          <textarea
            id="o-desc"
            rows={4}
            value={form.description}
            onChange={(e) => set("description", e.target.value)}
            className="w-full resize-y rounded-md border border-border bg-surface-raised px-3 py-2 text-[13.5px] leading-6 outline-none focus:border-accent focus:ring-2 focus:ring-accent/20"
          />
        </Field>
        <div className="sm:col-span-2">
          <CustomFieldsSection def={fieldsDef} form={custom} errors={errors.fields} members={members} idPrefix="o-cf" />
        </div>
      </form>
    </Dialog>
  );
}
