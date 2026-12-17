"use client";

import { useMemo, useState, type FormEvent } from "react";
import { useRouter } from "next/navigation";
import { Building2, KeyRound, Network, Users } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { CreatedCompany } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { COMPANY_STORAGE_KEY, useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { LOCALES, useI18n, type Locale } from "@/lib/i18n";
import { slugify, timeZones } from "@/lib/org";

const CURRENCIES = ["INR", "USD", "EUR", "GBP", "AED", "SGD", "AUD", "CAD"];

export default function OnboardingPage() {
  const { t, locale } = useI18n();
  const { me, request, reloadMe } = useAuth();
  const { switchTo, companies } = useCompany();
  const router = useRouter();
  const zones = useMemo(timeZones, []);
  const [form, setForm] = useState({
    name: "",
    legal_name: "",
    slug: "",
    timezone: me?.user.timezone ?? "Asia/Kolkata",
    currency: "INR",
    locale: (me?.user.locale ?? locale) as Locale,
  });
  const [slugTouched, setSlugTouched] = useState(false);
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const slug = slugTouched ? form.slug : slugify(form.name);

  const set = (k: keyof typeof form) => (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement>) =>
    setForm((f) => ({ ...f, [k]: e.target.value }));

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const created = await request<CreatedCompany>("/api/v1/companies", {
        method: "POST",
        body: { ...form, slug: slug || undefined, legal_name: form.legal_name || undefined },
      });
      localStorage.setItem(COMPANY_STORAGE_KEY, created.id);
      await reloadMe();
      switchTo(created.id);
      router.push("/");
    } catch (err) {
      setErrors(toFormErrors(err));
      setBusy(false);
    }
  };

  const steps = [
    { icon: Building2, text: t("onboarding.includes.hq") },
    { icon: KeyRound, text: t("onboarding.includes.roles") },
    { icon: Users, text: t("onboarding.includes.owner") },
    { icon: Network, text: t("onboarding.includes.next") },
  ];

  return (
    <div className="mx-auto grid max-w-5xl gap-8 lg:grid-cols-[1fr_340px]">
      <form onSubmit={submit} noValidate className="flex flex-col gap-6">
        <header>
          <div className="mb-2 text-[12px] font-medium tracking-wider text-saffron uppercase">
            {companies.length ? t("onboarding.eyebrowAnother") : t("onboarding.eyebrow")}
          </div>
          <h1 className="text-[28px] font-semibold tracking-[-0.02em]">{t("onboarding.title")}</h1>
          <p className="mt-1 text-sm text-ink-muted">{t("onboarding.subtitle")}</p>
        </header>
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        <Card className="grid gap-5 p-5 sm:grid-cols-2">
          <Field label={t("company.field.name")} htmlFor="name" className="sm:col-span-2" error={fieldMessage(t("company.field.name"), errors.fields.name)}>
            <Input id="name" value={form.name} onChange={set("name")} required autoFocus invalid={!!errors.fields.name} placeholder={t("onboarding.namePlaceholder")} />
          </Field>
          <Field label={t("company.field.legalName")} htmlFor="legal_name" hint={t("onboarding.legalHint")}>
            <Input id="legal_name" value={form.legal_name} onChange={set("legal_name")} />
          </Field>
          <Field label={t("company.field.slug")} htmlFor="slug" hint={t("onboarding.slugHint")} error={fieldMessage(t("company.field.slug"), errors.fields.slug)}>
            <Input
              id="slug"
              value={slug}
              onChange={(e) => {
                setSlugTouched(true);
                setForm((f) => ({ ...f, slug: e.target.value.toLowerCase() }));
              }}
              invalid={!!errors.fields.slug}
              className="font-mono text-[13px]"
            />
          </Field>
          <Field label={t("field.timezone")} htmlFor="timezone" error={fieldMessage(t("field.timezone"), errors.fields.timezone)}>
            <Select id="timezone" value={form.timezone} onChange={set("timezone")}>
              {!zones.includes(form.timezone) && <option value={form.timezone}>{form.timezone}</option>}
              {zones.map((z) => (
                <option key={z} value={z}>
                  {z.replaceAll("_", " ")}
                </option>
              ))}
            </Select>
          </Field>
          <Field label={t("company.field.currency")} htmlFor="currency" error={fieldMessage(t("company.field.currency"), errors.fields.currency)}>
            <Select id="currency" value={form.currency} onChange={set("currency")}>
              {CURRENCIES.map((c) => (
                <option key={c} value={c}>
                  {c}
                </option>
              ))}
            </Select>
          </Field>
          <Field label={t("company.field.locale")} htmlFor="locale" hint={t("onboarding.localeHint")}>
            <Select id="locale" value={form.locale} onChange={set("locale")}>
              {LOCALES.map((l) => (
                <option key={l} value={l}>
                  {t(`lang.${l}`)}
                </option>
              ))}
            </Select>
          </Field>
        </Card>
        <div className="flex justify-end gap-2">
          {companies.length > 0 && (
            <Button variant="ghost" onClick={() => router.back()}>
              {t("common.cancel")}
            </Button>
          )}
          <Button type="submit" variant="primary" loading={busy} disabled={!form.name.trim()}>
            {t("onboarding.submit")}
          </Button>
        </div>
      </form>

      <aside className="h-fit rounded-xl border border-border bg-surface-sunken/60 p-5 lg:mt-[88px]">
        <h2 className="text-[13px] font-semibold">{t("onboarding.includes.title")}</h2>
        <ul className="mt-4 flex flex-col gap-4">
          {steps.map(({ icon: Icon, text }) => (
            <li key={text} className="flex gap-3 text-[13px] leading-5 text-ink-muted">
              <span className="grid size-7 shrink-0 place-items-center rounded-md border border-border bg-surface-raised">
                <Icon className="size-3.5 text-accent" aria-hidden />
              </span>
              {text}
            </li>
          ))}
        </ul>
      </aside>
    </div>
  );
}
