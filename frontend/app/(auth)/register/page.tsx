"use client";

import { Suspense, useEffect, useState, type FormEvent } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";

import { GoogleSignIn } from "@/components/auth/google-button";
import { Button } from "@/components/ui/button";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { safeNext, useAuth } from "@/lib/auth";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";

export default function RegisterPage() {
  return (
    <Suspense>
      <RegisterForm />
    </Suspense>
  );
}

function RegisterForm() {
  const { t, locale } = useI18n();
  const { register, status } = useAuth();
  const router = useRouter();
  const params = useSearchParams();
  const next = safeNext(params.get("next"));
  const [form, setForm] = useState({ full_name: "", email: params.get("email") ?? "", password: "" });
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });

  useEffect(() => {
    if (status === "authenticated") router.replace(next);
  }, [status, router, next]);

  const set = (k: keyof typeof form) => (e: React.ChangeEvent<HTMLInputElement>) => setForm((f) => ({ ...f, [k]: e.target.value }));

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      await register({ ...form, locale });
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form onSubmit={submit} className="flex flex-col gap-5" noValidate>
      <div>
        <h1 className="text-[20px] font-semibold tracking-[-0.015em]">{t("auth.register.title")}</h1>
        <p className="mt-1.5 text-[13.5px] text-ink-muted">{t("auth.register.subtitle")}</p>
      </div>
      {errors.form && <Alert tone="danger">{errors.form}</Alert>}
      <GoogleSignIn next={next} />
      <Field label={t("field.fullName")} htmlFor="full_name" error={fieldMessage(t("field.fullName"), errors.fields.full_name)}>
        <Input id="full_name" autoComplete="name" value={form.full_name} onChange={set("full_name")} invalid={!!errors.fields.full_name} required autoFocus />
      </Field>
      <Field label={t("field.email")} htmlFor="email" error={fieldMessage(t("field.email"), errors.fields.email)}>
        <Input id="email" type="email" autoComplete="email" value={form.email} onChange={set("email")} invalid={!!errors.fields.email} required />
      </Field>
      <Field
        label={t("field.password")}
        htmlFor="password"
        error={fieldMessage(t("field.password"), errors.fields.password)}
        hint={t("auth.register.passwordHint")}
      >
        <Input id="password" type="password" autoComplete="new-password" value={form.password} onChange={set("password")} invalid={!!errors.fields.password} required />
      </Field>
      <Button type="submit" variant="primary" loading={busy} className="h-10 justify-center">
        {t("auth.register.submit")}
      </Button>
      <p className="text-center text-[13px] text-ink-muted">
        {t("auth.register.haveAccount")}{" "}
        <Link href={next === "/" ? "/login" : `/login?next=${encodeURIComponent(next)}`} className="font-medium text-accent hover:underline">
          {t("auth.login.submit")}
        </Link>
      </p>
    </form>
  );
}
