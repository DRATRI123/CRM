"use client";

import { Suspense, useState, type FormEvent } from "react";
import Link from "next/link";
import { useSearchParams } from "next/navigation";

import { Button } from "@/components/ui/button";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { apiRequest } from "@/lib/api";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";

function ResetForm() {
  const { t } = useI18n();
  const token = useSearchParams().get("token");
  const [password, setPassword] = useState("");
  const [done, setDone] = useState(false);
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      await apiRequest("/api/v1/auth/password/reset", { method: "POST", body: { token, new_password: password } });
      setDone(true);
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex flex-col gap-5">
      <h1 className="text-[20px] font-semibold tracking-[-0.015em]">{t("auth.reset.title")}</h1>
      {!token ? (
        <Alert tone="danger">{t("auth.reset.missingToken")}</Alert>
      ) : done ? (
        <Alert tone="success">{t("auth.reset.done")}</Alert>
      ) : (
        <form onSubmit={submit} className="flex flex-col gap-5" noValidate>
          {errors.form && <Alert tone="danger">{errors.form}</Alert>}
          <Field
            label={t("field.newPassword")}
            htmlFor="new_password"
            error={fieldMessage(t("field.newPassword"), errors.fields.new_password)}
            hint={t("auth.register.passwordHint")}
          >
            <Input id="new_password" type="password" autoComplete="new-password" value={password} onChange={(e) => setPassword(e.target.value)} invalid={!!errors.fields.new_password} required autoFocus />
          </Field>
          <Button type="submit" variant="primary" loading={busy} className="h-10 justify-center">
            {t("auth.reset.submit")}
          </Button>
        </form>
      )}
      {token ? (
        <Link href="/login" className="self-center text-[13px] text-accent hover:underline">
          {done ? t("auth.login.submit") : t("auth.forgot.backToLogin")}
        </Link>
      ) : (
        <Link href="/forgot-password" className="self-center text-[13px] text-accent hover:underline">
          {t("auth.forgot.submit")}
        </Link>
      )}
    </div>
  );
}

export default function ResetPasswordPage() {
  return (
    <Suspense>
      <ResetForm />
    </Suspense>
  );
}
