"use client";

import { useEffect, useMemo, useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Card, CardBody, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import type { UserProfile } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { LOCALES, useI18n, type Locale } from "@/lib/i18n";

const selectClass =
  "h-9 w-full rounded-md border border-border bg-surface-raised px-2.5 text-sm text-ink outline-none hover:border-border-strong focus:border-accent focus:shadow-[0_0_0_3px_var(--ring)]";

function timeZones(): string[] {
  try {
    return Intl.supportedValuesOf("timeZone");
  } catch {
    return ["Asia/Kolkata", "UTC"];
  }
}

export default function ProfilePage() {
  const { t, setLocale } = useI18n();
  const { me, request, reloadMe } = useAuth();
  const user = me!.user;
  const [form, setForm] = useState({
    full_name: user.full_name,
    display_name: user.display_name ?? "",
    phone: user.phone ?? "",
    locale: user.locale,
    timezone: user.timezone,
  });
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const zones = useMemo(timeZones, []);

  useEffect(() => setSaved(false), [form]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const updated = await request<UserProfile>("/api/v1/me", { method: "PATCH", body: form });
      setLocale(updated.locale);
      await reloadMe();
      setSaved(true);
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };

  const set = (k: keyof typeof form) => (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement>) =>
    setForm((f) => ({ ...f, [k]: e.target.value }));

  const initials = user.full_name
    .split(/\s+/)
    .map((p) => p[0])
    .slice(0, 2)
    .join("")
    .toUpperCase();

  return (
    <form onSubmit={submit} className="flex max-w-3xl flex-col gap-6" noValidate>
      <header className="flex items-center gap-4">
        <div className="grid size-14 place-items-center rounded-full bg-gradient-to-br from-accent to-[color-mix(in_oklab,var(--accent)_55%,var(--saffron))] text-[18px] font-semibold text-accent-ink">
          {initials}
        </div>
        <div>
          <h1 className="text-[26px] font-semibold tracking-[-0.02em]">{t("profile.title")}</h1>
          <p className="text-sm text-ink-muted">{t("profile.subtitle")}</p>
        </div>
      </header>

      {errors.form && <Alert tone="danger">{errors.form}</Alert>}

      <Card>
        <CardBody className="grid gap-5 pt-5 sm:grid-cols-2">
          <Field label={t("field.fullName")} htmlFor="full_name" error={fieldMessage(t("field.fullName"), errors.fields.full_name)}>
            <Input id="full_name" value={form.full_name} onChange={set("full_name")} invalid={!!errors.fields.full_name} />
          </Field>
          <Field label={t("field.displayName")} htmlFor="display_name" error={fieldMessage(t("field.displayName"), errors.fields.display_name)}>
            <Input id="display_name" value={form.display_name} onChange={set("display_name")} />
          </Field>
          <Field label={t("field.email")} htmlFor="email" hint={t("profile.emailHint")}>
            <Input id="email" value={user.email} disabled />
          </Field>
          <Field label={t("field.phone")} htmlFor="phone" error={fieldMessage(t("field.phone"), errors.fields.phone)}>
            <Input id="phone" type="tel" value={form.phone} onChange={set("phone")} invalid={!!errors.fields.phone} placeholder="+91 98765 43210" />
          </Field>
        </CardBody>
      </Card>

      <Card>
        <CardHeader>
          <div>
            <CardTitle>{t("profile.preferences")}</CardTitle>
            <CardDescription>{t("profile.preferencesHint")}</CardDescription>
          </div>
        </CardHeader>
        <CardBody className="grid gap-5 sm:grid-cols-2">
          <Field label={t("field.language")} htmlFor="locale">
            <select id="locale" className={selectClass} value={form.locale} onChange={set("locale")}>
              {LOCALES.map((l: Locale) => (
                <option key={l} value={l}>
                  {t(`lang.${l}`)}
                </option>
              ))}
            </select>
          </Field>
          <Field label={t("field.timezone")} htmlFor="timezone" error={fieldMessage(t("field.timezone"), errors.fields.timezone)}>
            <select id="timezone" className={selectClass} value={form.timezone} onChange={set("timezone")}>
              {!zones.includes(form.timezone) && <option value={form.timezone}>{form.timezone}</option>}
              {zones.map((z) => (
                <option key={z} value={z}>
                  {z.replaceAll("_", " ")}
                </option>
              ))}
            </select>
          </Field>
        </CardBody>
      </Card>

      <div className="flex items-center justify-end gap-3">
        {saved && <span className="text-[13px] text-success">{t("common.saved")}</span>}
        <Button type="submit" variant="primary" loading={busy}>
          {t("common.save")}
        </Button>
      </div>
    </form>
  );
}
