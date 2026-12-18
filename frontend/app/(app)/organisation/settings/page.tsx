"use client";

import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";

import { AddressFields } from "@/components/org/address-fields";
import { CompanyMark } from "@/components/shell/company-switcher";
import { Button } from "@/components/ui/button";
import { Card, CardBody, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { Address, CompanyProfile } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { LOCALES, useI18n } from "@/lib/i18n";
import { timeZones } from "@/lib/org";
import { useResource } from "@/lib/use-resource";

type TextKey = "name" | "legal_name" | "registration_number" | "tax_id" | "email" | "phone" | "website" | "logo_url";
type Form = Record<TextKey, string> & { brand_color: string; timezone: string; currency: string; locale: string; address: Address; audit_retention_days: number };
const RETENTION_YEARS = [1, 2, 3, 5, 7, 10];
const SWATCHES = ["#0F6E5F", "#D9731A", "#3F5BA9", "#8A4FA3", "#A8493B", "#2D7F94", "#1F2937"];

function toForm(p: CompanyProfile): Form {
  return {
    name: p.name,
    legal_name: p.legal_name ?? "",
    registration_number: p.registration_number ?? "",
    tax_id: p.tax_id ?? "",
    email: p.email ?? "",
    phone: p.phone ?? "",
    website: p.website ?? "",
    logo_url: p.logo_url ?? "",
    brand_color: p.brand_color ?? "",
    timezone: p.timezone,
    currency: p.currency,
    locale: p.locale,
    address: p.address,
    audit_retention_days: p.audit_retention_days,
  };
}

export default function CompanySettingsPage() {
  const { t } = useI18n();
  const { reloadMe } = useAuth();
  const { api, can, active } = useCompany();
  const fetcher = useCallback(() => api<CompanyProfile>("/api/v1/company"), [api]);
  const { data, loading, error, setData } = useResource(active ? fetcher : null);
  const zones = useMemo(timeZones, []);
  const [form, setForm] = useState<Form | null>(null);
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const editable = can("company.profile.edit");

  useEffect(() => {
    if (data) setForm(toForm(data));
  }, [data]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!form || !data) return;
    setBusy(true);
    setSaved(false);
    setErrors({ fields: {} });
    try {
      const updated = await api<CompanyProfile>("/api/v1/company", { method: "PATCH", body: { ...form, version: data.version } });
      setData(() => updated);
      setSaved(true);
      await reloadMe(); // name / colour appear in the switcher
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };

  if (error) return <Alert tone="danger">{toFormErrors(error).form}</Alert>;
  if (loading || !form || !data)
    return (
      <Card>
        <SkeletonRows rows={4} />
      </Card>
    );

  const set = (k: keyof Form) => (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement>) => {
    setSaved(false);
    setForm((f) => f && { ...f, [k]: e.target.value });
  };
  const text = (k: TextKey, label: string, props: React.InputHTMLAttributes<HTMLInputElement> = {}) => (
    <Field label={label} htmlFor={`c-${k}`} error={fieldMessage(label, errors.fields[k])}>
      <Input id={`c-${k}`} value={form[k]} onChange={set(k)} disabled={!editable} invalid={!!errors.fields[k]} {...props} />
    </Field>
  );

  return (
    <form onSubmit={submit} noValidate className="flex max-w-4xl flex-col gap-6">
      <PageHeader
        title={t("nav.companySettings")}
        description={t("settings.subtitle")}
        eyebrow={
          <span className="flex items-center gap-2">
            <CompanyMark name={form.name || data.name} color={form.brand_color || null} size="sm" />
            <span className="font-mono">{data.slug}</span>
          </span>
        }
      />
      {errors.form && <Alert tone="danger">{errors.form}</Alert>}
      {!editable && <Alert tone="info">{t("settings.readOnly")}</Alert>}

      <Card>
        <CardHeader>
          <div>
            <CardTitle>{t("settings.identity")}</CardTitle>
            <CardDescription>{t("settings.identityHint")}</CardDescription>
          </div>
        </CardHeader>
        <CardBody className="grid gap-5 sm:grid-cols-2">
          {text("name", t("company.field.name"))}
          {text("legal_name", t("company.field.legalName"))}
          {text("registration_number", t("company.field.registration"))}
          {text("tax_id", t("company.field.taxId"), { className: "font-mono uppercase", placeholder: "24AAACS1234A1Z5" })}
          {text("email", t("field.email"), { type: "email" })}
          {text("phone", t("field.phone"), { type: "tel" })}
          {text("website", t("company.field.website"), { type: "url", placeholder: "https://" })}
        </CardBody>
      </Card>

      <Card>
        <CardHeader>
          <div>
            <CardTitle>{t("settings.branding")}</CardTitle>
            <CardDescription>{t("settings.brandingHint")}</CardDescription>
          </div>
        </CardHeader>
        <CardBody className="grid gap-5 sm:grid-cols-2">
          {text("logo_url", t("company.field.logoUrl"), { type: "url", placeholder: "https://" })}
          <Field label={t("company.field.brandColor")} htmlFor="c-brand" error={fieldMessage(t("company.field.brandColor"), errors.fields.brand_color)}>
            <div className="flex items-center gap-2">
              {SWATCHES.map((c) => (
                <button
                  key={c}
                  type="button"
                  disabled={!editable}
                  onClick={() => setForm((f) => f && { ...f, brand_color: c })}
                  aria-label={c}
                  aria-pressed={form.brand_color.toLowerCase() === c.toLowerCase()}
                  className="size-7 rounded-full ring-offset-2 ring-offset-surface transition aria-pressed:ring-2 aria-pressed:ring-ink disabled:opacity-50"
                  style={{ background: c }}
                />
              ))}
              <Input id="c-brand" value={form.brand_color} onChange={set("brand_color")} disabled={!editable} className="ml-1 w-28 font-mono" placeholder="#0F6E5F" invalid={!!errors.fields.brand_color} />
            </div>
          </Field>
        </CardBody>
      </Card>

      <Card>
        <CardHeader>
          <div>
            <CardTitle>{t("settings.regional")}</CardTitle>
            <CardDescription>{t("settings.regionalHint")}</CardDescription>
          </div>
        </CardHeader>
        <CardBody className="grid gap-5 sm:grid-cols-3">
          <Field label={t("field.timezone")} htmlFor="c-tz" error={fieldMessage(t("field.timezone"), errors.fields.timezone)}>
            <Select id="c-tz" value={form.timezone} onChange={set("timezone")} disabled={!editable}>
              {!zones.includes(form.timezone) && <option value={form.timezone}>{form.timezone}</option>}
              {zones.map((z) => (
                <option key={z} value={z}>{z.replaceAll("_", " ")}</option>
              ))}
            </Select>
          </Field>
          <Field label={t("company.field.currency")} htmlFor="c-currency" error={fieldMessage(t("company.field.currency"), errors.fields.currency)}>
            <Input id="c-currency" value={form.currency} onChange={set("currency")} maxLength={3} className="font-mono uppercase" disabled={!editable} invalid={!!errors.fields.currency} />
          </Field>
          <Field label={t("company.field.locale")} htmlFor="c-locale">
            <Select id="c-locale" value={form.locale} onChange={set("locale")} disabled={!editable}>
              {LOCALES.map((l) => (
                <option key={l} value={l}>{t(`lang.${l}`)}</option>
              ))}
            </Select>
          </Field>
        </CardBody>
      </Card>

      <Card>
        <CardBody className="pt-5">
          <AddressFields idPrefix="c" disabled={!editable} value={form.address} onChange={(address) => setForm((f) => f && { ...f, address })} />
          {errors.fields.address && <p className="mt-2 text-[12.5px] text-danger">{errors.fields.address}</p>}
        </CardBody>
      </Card>

      <Card>
        <CardHeader>
          <div>
            <CardTitle>{t("settings.records")}</CardTitle>
            <CardDescription>{t("settings.recordsHint")}</CardDescription>
          </div>
        </CardHeader>
        <CardBody className="grid gap-5 sm:grid-cols-3">
          <Field
            label={t("settings.auditRetention")}
            htmlFor="c-retention"
            hint={t("settings.auditRetentionHint")}
            error={fieldMessage(t("settings.auditRetention"), errors.fields.audit_retention_days)}
          >
            <Select
              id="c-retention"
              value={String(form.audit_retention_days)}
              onChange={(e) => {
                setSaved(false);
                const days = Number(e.target.value);
                setForm((f) => f && { ...f, audit_retention_days: days });
              }}
              disabled={!editable}
            >
              {!RETENTION_YEARS.some((y) => y * 365 === form.audit_retention_days) && (
                <option value={form.audit_retention_days}>{t("settings.retentionDays", { n: form.audit_retention_days })}</option>
              )}
              {RETENTION_YEARS.map((y) => (
                <option key={y} value={y * 365}>{y === 1 ? t("settings.retentionYear") : t("settings.retentionYears", { n: y })}</option>
              ))}
            </Select>
          </Field>
        </CardBody>
      </Card>

      {editable && (
        <div className="flex items-center justify-end gap-3">
          {saved && <span className="text-[13px] text-success">{t("common.saved")}</span>}
          <Button type="submit" variant="primary" loading={busy}>
            {t("common.save")}
          </Button>
        </div>
      )}
    </form>
  );
}
