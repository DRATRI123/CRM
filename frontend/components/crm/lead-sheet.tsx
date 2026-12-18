"use client";

import { useState, type FormEvent } from "react";

import { CustomFieldsSection, useCustomForm, useEntityFields } from "@/components/custom/entity-fields";
import { AddressFields } from "@/components/org/address-fields";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { Address, Lead, LeadSource, Member } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { applyPatch, isQueued } from "@/lib/offline/engine";

import { DuplicateHint } from "./duplicates";
import { OwnerSelect } from "./owner-select";
import { TagInput } from "./tag-input";

type Form = {
  full_name: string;
  company_name: string;
  title: string;
  email: string;
  phone: string;
  source_id: string;
  estimated_value: string;
  description: string;
  tags: string[];
  address: Address;
  owner_user_id: string;
};

function initial(lead: Lead | null, me: string): Form {
  return {
    full_name: lead?.full_name ?? "",
    company_name: lead?.company_name ?? "",
    title: lead?.title ?? "",
    email: lead?.email ?? "",
    phone: lead?.phone ?? "",
    source_id: lead?.source_id ?? "",
    estimated_value: lead?.estimated_value ?? "",
    description: lead?.description ?? "",
    tags: lead?.tags ?? [],
    address: lead?.address ?? {},
    owner_user_id: lead?.owner_user_id ?? me,
  };
}

/** Create a lead, or edit one (`lead` given). */
export function LeadSheet({
  open,
  lead,
  onClose,
  onSaved,
  sources,
  members,
  tagSuggestions,
}: {
  open: boolean;
  lead: Lead | null;
  onClose: () => void;
  onSaved: (lead: Lead) => void;
  sources: LeadSource[];
  members: Member[];
  tagSuggestions: string[];
}) {
  const { t } = useI18n();
  const { me } = useAuth();
  const { api, can } = useCompany();
  const myId = me?.user.id ?? "";
  const [form, setForm] = useState<Form>(() => initial(lead, myId));
  const [key, setKey] = useState<string>();
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const [dupes, setDupes] = useState(0);
  const [anyway, setAnyway] = useState(false);
  const fieldsDef = useEntityFields("lead");
  const custom = useCustomForm(fieldsDef);
  const k = open ? (lead ? `${lead.id}:${lead.version}` : "new") : undefined;
  if (k !== key) {
    setKey(k);
    custom.reset(lead ?? null);
    setForm(initial(lead, myId));
    setErrors({ fields: {} });
    setAnyway(false);
    setDupes(0);
  }
  const set = <F extends keyof Form>(f: F, v: Form[F]) => setForm((x) => ({ ...x, [f]: v }));
  const err = (f: string, label: string) => fieldMessage(label, errors.fields[f]);
  const canAssign = !lead && can("crm.leads.assign") && members.length > 0;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    const common = {
      full_name: form.full_name,
      company_name: form.company_name,
      title: form.title,
      email: form.email,
      phone: form.phone,
      source_id: form.source_id || null,
      estimated_value: form.estimated_value,
      description: form.description,
      tags: form.tags,
      address: form.address,
      custom: custom.patch(),
    };
    try {
      const saved = lead
        ? await api<Lead>(`/api/v1/leads/${lead.id}`, {
            method: "PATCH",
            body: { ...common, version: lead.version },
            offline: { label: t("offline.label.editLead", { name: lead.full_name }), base: lead },
          })
        : await api<Lead>("/api/v1/leads", {
            method: "POST",
            body: { ...common, owner_user_id: canAssign ? form.owner_user_id : undefined, allow_duplicate: anyway },
            offline: { label: t("offline.label.newLead", { name: form.full_name }) },
          });
      onSaved(saved);
      onClose();
    } catch (ex) {
      if (isQueued(ex)) {
        if (lead) onSaved(applyPatch(lead, common));
        onClose();
        return;
      }
      setErrors(toFormErrors(ex));
    } finally {
      setBusy(false);
    }
  };

  const activeSources = sources.filter((s) => s.is_active || s.id === lead?.source_id);
  const blocked = !lead && dupes > 0 && !anyway;

  return (
    <Dialog
      open={open}
      onClose={onClose}
      side
      title={lead ? t("crm.lead.edit") : t("crm.lead.new")}
      description={lead ? undefined : t("crm.lead.newHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="lead-form" variant="primary" loading={busy} disabled={blocked}>
            {lead ? t("common.save") : t("crm.lead.create")}
          </Button>
        </>
      }
    >
      <form id="lead-form" onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-2">
        {errors.form && (
          <div className="sm:col-span-2">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        <Field label={t("crm.field.fullName")} htmlFor="l-name" className="sm:col-span-2" error={err("full_name", t("crm.field.fullName"))}>
          <Input id="l-name" value={form.full_name} onChange={(e) => set("full_name", e.target.value)} autoFocus autoComplete="off" />
        </Field>
        <Field label={t("crm.field.companyName")} htmlFor="l-company" error={err("company_name", t("crm.field.companyName"))}>
          <Input id="l-company" value={form.company_name} onChange={(e) => set("company_name", e.target.value)} />
        </Field>
        <Field label={t("crm.field.title")} htmlFor="l-title" error={err("title", t("crm.field.title"))}>
          <Input id="l-title" value={form.title} onChange={(e) => set("title", e.target.value)} />
        </Field>
        <Field label={t("crm.field.email")} htmlFor="l-email" error={err("email", t("crm.field.email"))}>
          <Input id="l-email" type="email" inputMode="email" value={form.email} onChange={(e) => set("email", e.target.value)} />
        </Field>
        <Field label={t("crm.field.phone")} htmlFor="l-phone" error={err("phone", t("crm.field.phone"))}>
          <Input id="l-phone" type="tel" inputMode="tel" value={form.phone} onChange={(e) => set("phone", e.target.value)} />
        </Field>
        <div className="sm:col-span-2">
          <DuplicateHint email={form.email} phone={form.phone} exclude={lead?.id} onResult={setDupes} />
          {!lead && dupes > 0 && (
            <label className="mt-2 flex items-center gap-2.5 text-[13px]">
              <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={anyway} onChange={(e) => setAnyway(e.target.checked)} />
              {t("crm.dup.createAnyway")}
            </label>
          )}
        </div>
        <Field label={t("crm.field.source")} htmlFor="l-source" error={err("source_id", t("crm.field.source"))}>
          <Select id="l-source" value={form.source_id} onChange={(e) => set("source_id", e.target.value)}>
            <option value="">{t("common.notSet")}</option>
            {activeSources.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </Select>
        </Field>
        <Field label={t("crm.field.value")} htmlFor="l-value" hint={t("crm.field.valueHint")} error={err("estimated_value", t("crm.field.value"))}>
          <Input id="l-value" inputMode="decimal" value={form.estimated_value} onChange={(e) => set("estimated_value", e.target.value)} className="font-mono tabular-nums" />
        </Field>
        {canAssign && (
          <Field label={t("crm.field.owner")} htmlFor="l-owner" className="sm:col-span-2" error={err("owner_user_id", t("crm.field.owner"))}>
            <OwnerSelect id="l-owner" value={form.owner_user_id} onChange={(v) => set("owner_user_id", v)} members={members} />
          </Field>
        )}
        <Field label={t("crm.field.tags")} htmlFor="l-tags" className="sm:col-span-2" error={err("tags", t("crm.field.tags"))}>
          <TagInput id="l-tags" value={form.tags} onChange={(v) => set("tags", v)} suggestions={tagSuggestions} />
        </Field>
        <Field label={t("crm.field.description")} htmlFor="l-desc" className="sm:col-span-2" error={err("description", t("crm.field.description"))}>
          <textarea
            id="l-desc"
            rows={3}
            value={form.description}
            onChange={(e) => set("description", e.target.value)}
            className="w-full rounded-md border border-border bg-surface-raised px-3 py-2 text-[13.5px] leading-6 outline-none focus:border-accent focus:ring-2 focus:ring-accent/20"
          />
        </Field>
        <div className="sm:col-span-2">
          <AddressFields idPrefix="l-addr" value={form.address} onChange={(a) => set("address", a)} />
          {errors.fields.address && <p className="mt-1.5 text-[12.5px] text-danger">{fieldMessage(t("address.title"), errors.fields.address)}</p>}
        </div>
        <div className="sm:col-span-2">
          <CustomFieldsSection def={fieldsDef} form={custom} errors={errors.fields} members={members} idPrefix="l-cf" />
        </div>
      </form>
    </Dialog>
  );
}
