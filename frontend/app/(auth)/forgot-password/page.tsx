"use client";

import { useState, type FormEvent } from "react";
import Link from "next/link";
import { ArrowLeft } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { apiRequest } from "@/lib/api";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";

export default function ForgotPasswordPage() {
  const { t } = useI18n();
  const [email, setEmail] = useState("");
  const [sent, setSent] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      await apiRequest("/api/v1/auth/password/forgot", { method: "POST", body: { email } });
      setSent(email);
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex flex-col gap-5">
      <div>
        <h1 className="text-[20px] font-semibold tracking-[-0.015em]">{t("auth.forgot.title")}</h1>
        <p className="mt-1.5 text-[13.5px] text-ink-muted">{t("auth.forgot.subtitle")}</p>
      </div>
      {sent ? (
        <Alert tone="success">{t("auth.forgot.sent", { email: sent })}</Alert>
      ) : (
        <form onSubmit={submit} className="flex flex-col gap-5" noValidate>
          {errors.form && <Alert tone="danger">{errors.form}</Alert>}
          <Field label={t("field.email")} htmlFor="email" error={fieldMessage(t("field.email"), errors.fields.email)}>
            <Input id="email" type="email" autoComplete="email" value={email} onChange={(e) => setEmail(e.target.value)} required autoFocus />
          </Field>
          <Button type="submit" variant="primary" loading={busy} className="h-10 justify-center">
            {t("auth.forgot.submit")}
          </Button>
        </form>
      )}
      <Link href="/login" className="inline-flex items-center gap-1 self-center text-[13px] text-ink-muted hover:text-ink">
        <ArrowLeft className="size-3.5" aria-hidden />
        {t("auth.forgot.backToLogin")}
      </Link>
    </div>
  );
}
