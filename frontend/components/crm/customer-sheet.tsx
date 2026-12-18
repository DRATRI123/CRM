"use client";

import { useState, type FormEvent } from "react";

import { CustomFieldsSection, useCustomForm, useEntityFields } from "@/components/custom/entity-fields";
import { AddressFields } from "@/components/org/address-fields";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { Tabs } from "@/components/ui/tabs";
import type { Address, Customer, CustomerDetail, CustomerKind, LeadSource, Member } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { applyPatch, isQueued } from "@/lib/offline/engine";

import { DuplicateHint } from "./duplicates";
import { OwnerSelect } from "./owner-select";
import { TagInput } from "./tag-input";

type Form = {
  kind: CustomerKind;
  display_name: string;
  legal_name: string;
  email: string;
  phone: string;
  website: string;
  tax_id: string;
  industry: string;
  source_id: string;
  tags: string[];
  owner_user_id: string;
  address: Address;
};

function initial(c: Customer | null, me: string): Form {
  return {
    kind: c?.kind ?? "business",
    display_name: c?.display_name ?? "",
    legal_name: c?.legal_name ?? "",
    email: c?.email ?? "",
    phone: c?.phone ?? "",
    website: c?.website ?? "",
    tax_id: c?.tax_id ?? "",
    industry: c?.industry ?? "",
    source_id: c?.source_id ?? "",
    tags: c?.tags ?? [],
    owner_user_id: c?.owner_user_id ?? me,
    address: {},
  };
}

export function CustomerSheet({
  open,
  customer,
  onClose,
  onSaved,
  sources,
  members,
  tagSuggestions,
}: {
  open: boolean;
  customer: Customer | null;
  onClose: () => void;
  onSaved: (c: CustomerDetail) => void;
  sources: LeadSource[];
  members: Member[];
  tagSuggestions: string[];
}) {
  const { t } = useI18n();
  const { me } = useAuth();
  const { api, can } = useCompany();
  const myId = me?.user.id ?? "";
  const [form, setForm] = useState<Form>(() => initial(customer, myId));
  const [key, setKey] = useState<string>();
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const [dupes, setDupes] = useState(0);
  const [anyway, setAnyway] = useState(false);
  const fieldsDef = useEntityFields("customer");
  const custom = useCustomForm(fieldsDef);
  const k = open ? (customer ? `${customer.id}:${customer.version}` : "new") : undefined;
  if (k !== key) {
    setKey(k);
    custom.reset(customer ?? null);
    setForm(initial(customer, myId));
    setErrors({ fields: {} });
    setDupes(0);
    setAnyway(false);
  }
  const set = <F extends keyof Form>(f: F, v: Form[F]) => setForm((x) => ({ ...x, [f]: v }));
  const err = (f: string, label: string) => fieldMessage(label, errors.fields[f]);
  const canAssign = !customer && can("crm.customers.assign") && members.length > 0;
  const business = form.kind === "business";

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    const common = {
      kind: form.kind,
      display_name: form.display_name,
      legal_name: business ? form.legal_name : "",
      email: form.email,
      phone: form.phone,
      website: form.website,
      tax_id: form.tax_id,
      industry: form.industry,
      source_id: form.source_id || null,
      tags: form.tags,
      custom: custom.patch(),
    };
    try {
      const saved = customer
        ? await api<CustomerDetail>(`/api/v1/customers/${customer.id}`, {
            method: "PATCH",
            body: { ...common, version: customer.version },
            offline: { label: t("offline.label.editCustomer", { name: customer.display_name }), base: customer },
          })
        : await api<CustomerDetail>("/api/v1/customers", {
            method: "POST",
            body: { ...common, address: form.address, owner_user_id: canAssign ? form.owner_user_id : undefined, allow_duplicate: anyway },
            offline: { label: t("offline.label.newCustomer", { name: form.display_name }) },
          });
      onSaved(saved);
      onClose();
    } catch (ex) {
      if (isQueued(ex)) {
        if (customer) onSaved(applyPatch(customer as CustomerDetail, common));
        onClose();
        return;
      }
      setErrors(toFormErrors(ex));
    } finally {
      setBusy(false);
    }
  };

  const activeSources = sources.filter((s) => s.is_active || s.id === customer?.source_id);
  return (
    <Dialog
      open={open}
      onClose={onClose}
      side
      title={customer ? t("crm.customer.edit") : t("crm.customer.new")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="customer-form" variant="primary" loading={busy} disabled={!customer && dupes > 0 && !anyway}>
            {customer ? t("common.save") : t("crm.customer.create")}
          </Button>
        </>
      }
    >
      <form id="customer-form" onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-2">
        {errors.form && (
          <div className="sm:col-span-2">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        <div className="sm:col-span-2">
          <Tabs<CustomerKind>
            value={form.kind}
            onChange={(v) => set("kind", v)}
            label={t("crm.field.kind")}
            items={[
              { key: "business", label: t("crm.kind.business") },
              { key: "individual", label: t("crm.kind.individual") },
            ]}
          />
        </div>
        <Field label={business ? t("crm.field.businessName") : t("crm.field.fullName")} htmlFor="c-name" className="sm:col-span-2" error={err("display_name", t("crm.field.name"))}>
          <Input id="c-name" value={form.display_name} onChange={(e) => set("display_name", e.target.value)} autoFocus />
        </Field>
        {business && (
          <Field label={t("crm.field.legalName")} htmlFor="c-legal" className="sm:col-span-2" error={err("legal_name", t("crm.field.legalName"))}>
            <Input id="c-legal" value={form.legal_name} onChange={(e) => set("legal_name", e.target.value)} />
          </Field>
        )}
        <Field label={t("crm.field.email")} htmlFor="c-email" error={err("email", t("crm.field.email"))}>
          <Input id="c-email" type="email" inputMode="email" value={form.email} onChange={(e) => set("email", e.target.value)} />
        </Field>
        <Field label={t("crm.field.phone")} htmlFor="c-phone" error={err("phone", t("crm.field.phone"))}>
          <Input id="c-phone" type="tel" inputMode="tel" value={form.phone} onChange={(e) => set("phone", e.target.value)} />
        </Field>
        <div className="sm:col-span-2">
          <DuplicateHint email={form.email} phone={form.phone} exclude={customer?.id} onResult={setDupes} />
          {!customer && dupes > 0 && (
            <label className="mt-2 flex items-center gap-2.5 text-[13px]">
              <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={anyway} onChange={(e) => setAnyway(e.target.checked)} />
              {t("crm.dup.createAnyway")}
            </label>
          )}
        </div>
        {business && (
          <>
            <Field label={t("crm.field.website")} htmlFor="c-web" error={err("website", t("crm.field.website"))}>
              <Input id="c-web" inputMode="url" value={form.website} onChange={(e) => set("website", e.target.value)} placeholder="example.in" />
            </Field>
            <Field label={t("crm.field.taxId")} htmlFor="c-tax" error={err("tax_id", t("crm.field.taxId"))}>
              <Input id="c-tax" value={form.tax_id} onChange={(e) => set("tax_id", e.target.value)} className="font-mono uppercase" />
            </Field>
            <Field label={t("crm.field.industry")} htmlFor="c-ind" error={err("industry", t("crm.field.industry"))}>
              <Input id="c-ind" value={form.industry} onChange={(e) => set("industry", e.target.value)} />
            </Field>
          </>
        )}
        <Field label={t("crm.field.source")} htmlFor="c-source" error={err("source_id", t("crm.field.source"))}>
          <Select id="c-source" value={form.source_id} onChange={(e) => set("source_id", e.target.value)}>
            <option value="">{t("common.notSet")}</option>
            {activeSources.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </Select>
        </Field>
        {canAssign && (
          <Field label={t("crm.field.owner")} htmlFor="c-owner" className="sm:col-span-2" error={err("owner_user_id", t("crm.field.owner"))}>
            <OwnerSelect id="c-owner" value={form.owner_user_id} onChange={(v) => set("owner_user_id", v)} members={members} />
          </Field>
        )}
        <Field label={t("crm.field.tags")} htmlFor="c-tags" className="sm:col-span-2" error={err("tags", t("crm.field.tags"))}>
          <TagInput id="c-tags" value={form.tags} onChange={(v) => set("tags", v)} suggestions={tagSuggestions} />
        </Field>
        {!customer && (
          <div className="sm:col-span-2">
            <AddressFields idPrefix="c-addr" value={form.address} onChange={(a) => set("address", a)} />
          </div>
        )}
        <div className="sm:col-span-2">
          <CustomFieldsSection def={fieldsDef} form={custom} errors={errors.fields} members={members} idPrefix="c-cf" />
        </div>
      </form>
    </Dialog>
  );
}
