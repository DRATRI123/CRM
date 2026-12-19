"use client";

import { Suspense, useEffect, useState, type FormEvent } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowLeft, ShieldCheck } from "lucide-react";

import { GoogleSignIn } from "@/components/auth/google-button";
import { Button } from "@/components/ui/button";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { safeNext, useAuth } from "@/lib/auth";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";

function LoginForm() {
  const { t, setLocale } = useI18n();
  const { login, completeMfa, status, me } = useAuth();
  const router = useRouter();
  const params = useSearchParams();
  const next = safeNext(params.get("next"));
  const googleError = params.get("google_error");

  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [mfaToken, setMfaToken] = useState<string | null>(null);
  const [code, setCode] = useState("");
  const [useRecovery, setUseRecovery] = useState(false);
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });

  // Back from Google: an error code in the query, or an MFA challenge in the fragment.
  useEffect(() => {
    if (googleError) {
      const key = `auth.google.error.${googleError}`;
      const known = ["cancelled", "expired", "no_account", "disabled", "locked", "rate_limited", "failed", "client_rejected"].includes(googleError);
      setErrors({ fields: {}, form: t((known ? key : "auth.google.error.failed") as Parameters<typeof t>[0]) });
    }
    const hash = typeof window === "undefined" ? "" : window.location.hash;
    const match = /^#mfa_token=([\w.-]+)$/.exec(hash);
    if (match) {
      setMfaToken(match[1] ?? null);
      window.history.replaceState(null, "", window.location.pathname + window.location.search);
    }
  }, [googleError, t]);

  useEffect(() => {
    if (status === "authenticated") {
      if (me) setLocale(me.user.locale);
      router.replace(next);
    }
  }, [status, me, next, router, setLocale]);

  const submitPassword = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const res = await login(email, password);
      if (res.status === "mfa_required") setMfaToken(res.mfa_token);
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };

  const submitCode = async (e: FormEvent) => {
    e.preventDefault();
    if (!mfaToken) return;
    setBusy(true);
    setErrors({ fields: {} });
    try {
      await completeMfa(mfaToken, code);
    } catch (err) {
      setErrors(toFormErrors(err));
      setCode("");
    } finally {
      setBusy(false);
    }
  };

  if (mfaToken) {
    return (
      <form onSubmit={submitCode} className="flex flex-col gap-5" noValidate>
        <div>
          <div className="mb-4 grid size-10 place-items-center rounded-lg bg-accent-soft text-accent">
            <ShieldCheck className="size-5" aria-hidden />
          </div>
          <h1 className="text-[20px] font-semibold tracking-[-0.015em]">{t("auth.mfa.title")}</h1>
          <p className="mt-1.5 text-[13.5px] text-ink-muted">{useRecovery ? t("auth.mfa.useRecovery") : t("auth.mfa.subtitle")}</p>
        </div>
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        <Field label={useRecovery ? t("auth.mfa.recoveryLabel") : t("field.code")} htmlFor="code">
          <Input
            id="code"
            value={code}
            onChange={(e) => setCode(e.target.value)}
            autoComplete="one-time-code"
            inputMode={useRecovery ? "text" : "numeric"}
            placeholder={useRecovery ? "xxxx-xxxx-xx" : "123 456"}
            className="h-11 text-center font-mono text-[18px] tracking-[0.3em]"
            autoFocus
            required
          />
        </Field>
        <Button type="submit" variant="primary" loading={busy} className="h-10 justify-center">
          {t("auth.mfa.verify")}
        </Button>
        <div className="flex items-center justify-between text-[13px]">
          <button type="button" className="inline-flex items-center gap-1 text-ink-muted hover:text-ink" onClick={() => { setMfaToken(null); setCode(""); setErrors({ fields: {} }); }}>
            <ArrowLeft className="size-3.5" aria-hidden />
            {t("common.back")}
          </button>
          <button type="button" className="text-accent hover:underline" onClick={() => { setUseRecovery((r) => !r); setCode(""); }}>
            {useRecovery ? t("auth.mfa.useApp") : t("auth.mfa.useRecovery")}
          </button>
        </div>
      </form>
    );
  }

  return (
    <form onSubmit={submitPassword} className="flex flex-col gap-5" noValidate>
      <div>
        <h1 className="text-[20px] font-semibold tracking-[-0.015em]">{t("auth.login.title")}</h1>
        <p className="mt-1.5 text-[13.5px] text-ink-muted">{t("auth.login.subtitle")}</p>
      </div>
      {errors.form && <Alert tone="danger">{errors.form}</Alert>}
      <GoogleSignIn next={next} />
      <Field label={t("field.email")} htmlFor="email" error={fieldMessage(t("field.email"), errors.fields.email)}>
        <Input id="email" type="email" autoComplete="username" value={email} onChange={(e) => setEmail(e.target.value)} required autoFocus />
      </Field>
      <div className="flex flex-col gap-1.5">
        <Field label={t("field.password")} htmlFor="password">
          <Input id="password" type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required />
        </Field>
        <Link href="/forgot-password" className="self-end text-[12.5px] text-accent hover:underline">
          {t("auth.login.forgot")}
        </Link>
      </div>
      <Button type="submit" variant="primary" loading={busy} className="h-10 justify-center">
        {t("auth.login.submit")}
      </Button>
      <p className="text-center text-[13px] text-ink-muted">
        {t("auth.login.noAccount")}{" "}
        <Link href={next === "/" ? "/register" : `/register?next=${encodeURIComponent(next)}`} className="font-medium text-accent hover:underline">
          {t("auth.login.createAccount")}
        </Link>
      </p>
    </form>
  );
}

export default function LoginPage() {
  return (
    <Suspense>
      <LoginForm />
    </Suspense>
  );
}
