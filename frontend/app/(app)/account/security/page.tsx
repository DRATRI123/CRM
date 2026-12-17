"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";
import { Check, Copy, KeyRound, Laptop, LogOut, ShieldCheck, ShieldOff, Smartphone } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardBody, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import type { LoginEvent, SessionInfo, TotpEnrollment } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { describeUserAgent } from "@/lib/ua";

const noErrors: FormErrors = { fields: {} };

function PasswordCard() {
  const { t } = useI18n();
  const { request } = useAuth();
  const [form, setForm] = useState({ current_password: "", new_password: "" });
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState(false);
  const [errors, setErrors] = useState(noErrors);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors(noErrors);
    setDone(false);
    try {
      await request("/api/v1/me/password", { method: "POST", body: form });
      setForm({ current_password: "", new_password: "" });
      setDone(true);
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Card>
      <CardHeader>
        <div>
          <CardTitle>{t("security.password.title")}</CardTitle>
          <CardDescription>{t("security.password.hint")}</CardDescription>
        </div>
        <KeyRound className="size-5 text-ink-subtle" aria-hidden />
      </CardHeader>
      <CardBody>
        <form onSubmit={submit} className="grid gap-4 sm:grid-cols-2" noValidate>
          {errors.form && <div className="sm:col-span-2"><Alert tone="danger">{errors.form}</Alert></div>}
          {done && <div className="sm:col-span-2"><Alert tone="success">{t("security.password.done")}</Alert></div>}
          <Field label={t("field.currentPassword")} htmlFor="current_password" error={fieldMessage(t("field.currentPassword"), errors.fields.current_password)}>
            <Input id="current_password" type="password" autoComplete="current-password" value={form.current_password} onChange={(e) => setForm((f) => ({ ...f, current_password: e.target.value }))} invalid={!!errors.fields.current_password} />
          </Field>
          <Field label={t("field.newPassword")} htmlFor="new_password" error={fieldMessage(t("field.newPassword"), errors.fields.new_password)} hint={t("auth.register.passwordHint")}>
            <Input id="new_password" type="password" autoComplete="new-password" value={form.new_password} onChange={(e) => setForm((f) => ({ ...f, new_password: e.target.value }))} invalid={!!errors.fields.new_password} />
          </Field>
          <div className="flex justify-end sm:col-span-2">
            <Button type="submit" loading={busy} disabled={!form.current_password || !form.new_password}>
              {t("security.password.submit")}
            </Button>
          </div>
        </form>
      </CardBody>
    </Card>
  );
}

function RecoveryCodesPanel({ codes, onDone }: { codes: string[]; onDone: () => void }) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  return (
    <div className="flex flex-col gap-4 rounded-lg border border-saffron/40 bg-saffron-soft/50 p-4">
      <div>
        <div className="text-[14px] font-semibold">{t("security.mfa.codesTitle")}</div>
        <p className="mt-1 text-[13px] text-ink-muted">{t("security.mfa.codesHint")}</p>
      </div>
      <ul className="grid grid-cols-2 gap-2 font-mono text-[13.5px] sm:grid-cols-5">
        {codes.map((c) => (
          <li key={c} className="rounded-md border border-border bg-surface-raised px-2 py-1.5 text-center">
            {c}
          </li>
        ))}
      </ul>
      <div className="flex justify-end gap-2">
        <Button
          size="sm"
          onClick={async () => {
            await navigator.clipboard.writeText(codes.join("\n"));
            setCopied(true);
          }}
        >
          {copied ? <Check className="size-3.5" aria-hidden /> : <Copy className="size-3.5" aria-hidden />}
          {copied ? t("common.copied") : t("common.copy")}
        </Button>
        <Button size="sm" variant="primary" onClick={onDone}>
          {t("security.mfa.codesDone")}
        </Button>
      </div>
    </div>
  );
}

function MfaCard() {
  const { t } = useI18n();
  const { me, request, reloadMe } = useAuth();
  const enabled = me!.user.mfa_enabled;
  const [enrollment, setEnrollment] = useState<TotpEnrollment | null>(null);
  const [codes, setCodes] = useState<string[] | null>(null);
  const [mode, setMode] = useState<"idle" | "disable" | "regenerate">("idle");
  const [code, setCode] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState(noErrors);

  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    setErrors(noErrors);
    try {
      await fn();
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };

  const start = () => run(async () => setEnrollment(await request<TotpEnrollment>("/api/v1/auth/mfa/totp/setup", { method: "POST", body: {} })));

  const confirm = (e: FormEvent) => {
    e.preventDefault();
    void run(async () => {
      const res = await request<{ recovery_codes: string[] }>("/api/v1/auth/mfa/totp/confirm", { method: "POST", body: { code } });
      setEnrollment(null);
      setCode("");
      setCodes(res.recovery_codes);
      await reloadMe();
    });
  };

  const disable = (e: FormEvent) => {
    e.preventDefault();
    void run(async () => {
      await request("/api/v1/auth/mfa/totp/disable", { method: "POST", body: { password, code } });
      setMode("idle");
      setPassword("");
      setCode("");
      await reloadMe();
    });
  };

  const regenerate = (e: FormEvent) => {
    e.preventDefault();
    void run(async () => {
      const res = await request<{ recovery_codes: string[] }>("/api/v1/auth/mfa/recovery-codes", { method: "POST", body: { password } });
      setMode("idle");
      setPassword("");
      setCodes(res.recovery_codes);
    });
  };

  return (
    <Card>
      <CardHeader>
        <div>
          <CardTitle className="flex items-center gap-2">
            {t("security.mfa.title")}
            {enabled && <Badge tone="success">On</Badge>}
          </CardTitle>
          <CardDescription>{enabled ? t("security.mfa.on") : t("security.mfa.off")}</CardDescription>
        </div>
        {enabled ? <ShieldCheck className="size-5 text-success" aria-hidden /> : <ShieldOff className="size-5 text-ink-subtle" aria-hidden />}
      </CardHeader>
      <CardBody className="flex flex-col gap-4">
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        {codes && <RecoveryCodesPanel codes={codes} onDone={() => setCodes(null)} />}

        {!enabled && !enrollment && !codes && (
          <div>
            <Button variant="primary" onClick={start} loading={busy}>
              {t("security.mfa.enable")}
            </Button>
          </div>
        )}

        {enrollment && (
          <form onSubmit={confirm} className="flex flex-col gap-4 sm:flex-row sm:items-start" noValidate>
            {/* eslint-disable-next-line @next/next/no-img-element -- data URL generated by the API */}
            <img
              src={`data:image/png;base64,${enrollment.qr_png_base64}`}
              alt="QR code for your authenticator app"
              className="size-44 shrink-0 rounded-lg border border-border bg-white p-2"
            />
            <div className="flex flex-1 flex-col gap-3">
              <p className="text-[13px] text-ink-muted">{t("security.mfa.scan")}</p>
              <div className="text-[12.5px] text-ink-subtle">
                {t("security.mfa.manual")}
                <code className="mt-1 block rounded-md bg-surface-sunken px-2 py-1.5 font-mono text-[12.5px] break-all text-ink">{enrollment.secret}</code>
              </div>
              <Field label={t("field.code")} htmlFor="totp" error={fieldMessage(t("field.code"), errors.fields.code)}>
                <Input id="totp" inputMode="numeric" autoComplete="one-time-code" value={code} onChange={(e) => setCode(e.target.value)} placeholder="123 456" className="max-w-40 font-mono tracking-widest" invalid={!!errors.fields.code} />
              </Field>
              <div className="flex gap-2">
                <Button type="submit" variant="primary" loading={busy} disabled={code.replace(/\s/g, "").length !== 6}>
                  {t("security.mfa.confirm")}
                </Button>
                <Button variant="ghost" onClick={() => { setEnrollment(null); setCode(""); setErrors(noErrors); }}>
                  {t("common.cancel")}
                </Button>
              </div>
            </div>
          </form>
        )}

        {enabled && !codes && mode === "idle" && (
          <div className="flex flex-wrap gap-2">
            <Button size="sm" onClick={() => setMode("regenerate")}>{t("security.mfa.regenerate")}</Button>
            <Button size="sm" variant="ghost" className="text-danger hover:text-danger" onClick={() => setMode("disable")}>
              {t("security.mfa.disable")}
            </Button>
          </div>
        )}

        {enabled && mode !== "idle" && (
          <form onSubmit={mode === "disable" ? disable : regenerate} className="grid gap-4 sm:grid-cols-2" noValidate>
            {mode === "disable" && <p className="text-[13px] text-ink-muted sm:col-span-2">{t("security.mfa.disableHint")}</p>}
            <Field label={t("field.password")} htmlFor="mfa_password" error={fieldMessage(t("field.password"), errors.fields.password)}>
              <Input id="mfa_password" type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} invalid={!!errors.fields.password} />
            </Field>
            {mode === "disable" && (
              <Field label={t("field.code")} htmlFor="mfa_code" error={fieldMessage(t("field.code"), errors.fields.code)}>
                <Input id="mfa_code" autoComplete="one-time-code" value={code} onChange={(e) => setCode(e.target.value)} invalid={!!errors.fields.code} />
              </Field>
            )}
            <div className="flex gap-2 sm:col-span-2">
              <Button type="submit" variant={mode === "disable" ? "danger" : "primary"} loading={busy}>
                {mode === "disable" ? t("security.mfa.disable") : t("security.mfa.regenerate")}
              </Button>
              <Button variant="ghost" onClick={() => { setMode("idle"); setErrors(noErrors); }}>
                {t("common.cancel")}
              </Button>
            </div>
          </form>
        )}
      </CardBody>
    </Card>
  );
}

function SessionsCard() {
  const { t, formatRelative } = useI18n();
  const { request } = useAuth();
  const [sessions, setSessions] = useState<SessionInfo[] | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [error, setError] = useState<string | undefined>();

  const load = useCallback(async () => {
    try {
      setSessions((await request<{ data: SessionInfo[] }>("/api/v1/me/sessions")).data);
    } catch (err) {
      setError(toFormErrors(err).form);
    }
  }, [request]);

  useEffect(() => {
    void load();
  }, [load]);

  const revoke = async (id: string | "others") => {
    setBusyId(id);
    try {
      if (id === "others") await request("/api/v1/me/sessions/revoke-others", { method: "POST", body: {} });
      else await request(`/api/v1/me/sessions/${id}`, { method: "DELETE" });
      await load();
    } catch (err) {
      setError(toFormErrors(err).form);
    } finally {
      setBusyId(null);
    }
  };

  const others = sessions?.filter((s) => !s.current).length ?? 0;

  return (
    <Card>
      <CardHeader>
        <div>
          <CardTitle>{t("security.sessions.title")}</CardTitle>
          <CardDescription>{t("security.sessions.hint")}</CardDescription>
        </div>
        {others > 0 && (
          <Button size="sm" onClick={() => void revoke("others")} loading={busyId === "others"}>
            <LogOut className="size-3.5" aria-hidden />
            {t("security.sessions.revokeOthers")}
          </Button>
        )}
      </CardHeader>
      <CardBody className="px-0">
        {error && <div className="px-5 pb-3"><Alert tone="danger">{error}</Alert></div>}
        {!sessions ? (
          <p className="px-5 text-[13px] text-ink-subtle">{t("common.loading")}</p>
        ) : (
          <ul className="divide-y divide-border border-t border-border">
            {sessions.map((s) => {
              const label = describeUserAgent(s.user_agent) ?? t("security.sessions.unknownDevice");
              const mobile = /iOS|Android/.test(label);
              const Icon = mobile ? Smartphone : Laptop;
              return (
                <li key={s.id} className="flex items-center gap-3 px-5 py-3">
                  <div className="grid size-9 shrink-0 place-items-center rounded-md bg-surface-sunken text-ink-muted">
                    <Icon className="size-4" aria-hidden />
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2 text-[13.5px] font-medium">
                      <span className="truncate">{label}</span>
                      {s.current && <Badge tone="accent">{t("security.sessions.current")}</Badge>}
                    </div>
                    <div className="text-[12px] text-ink-subtle">
                      {[s.ip_address, t("security.sessions.lastActive", { time: formatRelative(new Date(s.last_seen_at)) })].filter(Boolean).join(" · ")}
                    </div>
                  </div>
                  {!s.current && (
                    <Button size="sm" variant="ghost" onClick={() => void revoke(s.id)} loading={busyId === s.id}>
                      {t("security.sessions.revoke")}
                    </Button>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </CardBody>
    </Card>
  );
}

function HistoryCard() {
  const { t, formatRelative } = useI18n();
  const { request } = useAuth();
  const [events, setEvents] = useState<LoginEvent[] | null>(null);

  useEffect(() => {
    request<{ data: LoginEvent[] }>("/api/v1/me/login-history?limit=20")
      .then((r) => setEvents(r.data))
      .catch(() => setEvents([]));
  }, [request]);

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t("security.history.title")}</CardTitle>
      </CardHeader>
      <CardBody className="px-0">
        <ul className="divide-y divide-border border-t border-border">
          {(events ?? []).map((e) => (
            <li key={e.id} className="flex items-center gap-3 px-5 py-2.5 text-[13px]">
              <span className={e.success ? "size-1.5 rounded-full bg-success" : "size-1.5 rounded-full bg-danger"} aria-hidden />
              <span className="w-40 shrink-0 font-medium">
                {e.success ? t("security.history.success") : t("security.history.failed")}
                {e.failure_reason && (
                  <span className="font-normal text-ink-subtle"> · {t(`security.history.reason.${e.failure_reason}` as MessageKey)}</span>
                )}
              </span>
              <span className="min-w-0 flex-1 truncate text-ink-muted">
                {[describeUserAgent(e.user_agent), e.ip_address].filter(Boolean).join(" · ")}
              </span>
              <span className="shrink-0 text-ink-subtle">{formatRelative(new Date(e.occurred_at))}</span>
            </li>
          ))}
        </ul>
      </CardBody>
    </Card>
  );
}

export default function SecurityPage() {
  const { t } = useI18n();
  return (
    <div className="flex max-w-3xl flex-col gap-6">
      <header>
        <h1 className="text-[26px] font-semibold tracking-[-0.02em]">{t("security.title")}</h1>
        <p className="mt-1.5 text-sm text-ink-muted">{t("security.subtitle")}</p>
      </header>
      <PasswordCard />
      <MfaCard />
      <SessionsCard />
      <HistoryCard />
    </div>
  );
}
