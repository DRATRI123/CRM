"use client";

import { Suspense, useCallback, useEffect, useState, type FormEvent, type ReactNode } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { Check, Copy, KeyRound, Mail, ServerCog, Sparkles } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Tabs } from "@/components/ui/tabs";
import { EmptyState, SkeletonRows } from "@/components/ui/page";
import { useAuth } from "@/lib/auth";
import { toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import type { MessageKey } from "@/lib/i18n/en";

type Source = "app" | "environment" | null;
type Settings = {
  email: { configured: boolean; source: Source; host?: string; port?: number; security?: "ssl" | "starttls"; username?: string; from: string };
  google: { configured: boolean; source: Source; client_id?: string; redirect_url: string };
  ai: { configured: boolean; source: Source; key_hint?: string; service_connected: boolean };
  signup_open: boolean;
};

const selectClass =
  "h-9 w-full rounded-md border border-border bg-surface-raised px-2.5 text-sm text-ink outline-none hover:border-border-strong focus:border-accent focus:shadow-[0_0_0_3px_var(--ring)]";

/** Mail servers people use most; "other" asks for the server. */
const PROVIDERS = {
  gmail: { host: "smtp.gmail.com", port: 465 },
  outlook: { host: "smtp.office365.com", port: 587 },
  yahoo: { host: "smtp.mail.yahoo.com", port: 465 },
  zoho: { host: "smtp.zoho.com", port: 465 },
  zohoIn: { host: "smtp.zoho.in", port: 465 },
  other: { host: "", port: 587 },
} as const;
type Provider = keyof typeof PROVIDERS;

function providerFor(host?: string): Provider {
  const hit = (Object.keys(PROVIDERS) as Provider[]).find((p) => p !== "other" && PROVIDERS[p].host === host);
  return hit ?? (host ? "other" : "gmail");
}

const cap = (m?: string) => (m ? m.charAt(0).toUpperCase() + m.slice(1) + (/[.!?]$/.test(m) ? "" : ".") : undefined);

type Section = "email" | "google" | "ai";
const SECTIONS: Section[] = ["email", "google", "ai"];

export default function ServerSetupPage() {
  return (
    <Suspense fallback={null}>
      <ServerSetup />
    </Suspense>
  );
}

function ServerSetup() {
  const { t } = useI18n();
  const router = useRouter();
  const params = useSearchParams();
  const asked = params.get("tab") as Section | null;
  const section: Section = asked && SECTIONS.includes(asked) ? asked : "email";
  const { me, request } = useAuth();
  const [settings, setSettings] = useState<Settings | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setSettings(await request<Settings>("/api/v1/server/settings"));
    } catch (e) {
      setError(toFormErrors(e).form ?? t("setup.loadFailed"));
    }
  }, [request, t]);
  useEffect(() => {
    if (me?.user.is_platform_admin) void load();
  }, [me, load]);

  if (!me?.user.is_platform_admin) {
    return <EmptyState icon={ServerCog} title={t("setup.notAdmin")} description={t("setup.notAdminHint")} />;
  }

  return (
    <div className="flex flex-col gap-6">
      <header>
        <h1 className="text-[26px] font-semibold tracking-[-0.02em]">{t("setup.title")}</h1>
        <p className="mt-1 max-w-2xl text-sm text-ink-muted">{t("setup.subtitle")}</p>
      </header>
      {error && <Alert tone="danger">{error}</Alert>}
      {!settings ? (
        <SkeletonRows rows={6} />
      ) : (
        <>
          <Tabs
            label={t("setup.title")}
            value={section}
            onChange={(k) => router.replace(`/setup?tab=${k}`)}
            items={SECTIONS.map((k) => ({
              key: k,
              label: `${settings[k].configured ? "✓ " : ""}${t(`setup.tab.${k}` as MessageKey)}`,
            }))}
          />
          {section === "email" && <EmailCard settings={settings} onSaved={setSettings} />}
          {section === "google" && <GoogleCard settings={settings} onSaved={setSettings} />}
          {section === "ai" && <AiCard settings={settings} onSaved={setSettings} />}
          <p className="text-[12.5px] text-ink-subtle">
            {t(settings.signup_open ? "int.setup.signupOpen" : "int.setup.signupClosed")}{" "}
            <Link href="/integrations" className="text-accent hover:underline">
              {t("setup.seeAll")}
            </Link>
          </p>
        </>
      )}
    </div>
  );
}

function Section({
  icon: Icon,
  title,
  what,
  configured,
  source,
  children,
}: {
  icon: typeof Mail;
  title: string;
  what: string;
  configured: boolean;
  source: Source;
  children: ReactNode;
}) {
  const { t } = useI18n();
  return (
    <Card className="p-5 sm:p-6">
      <div className="mb-4 flex items-start justify-between gap-3">
        <div className="flex items-start gap-3">
          <span className="grid size-9 shrink-0 place-items-center rounded-md bg-surface-sunken text-ink-muted">
            <Icon className="size-4" aria-hidden />
          </span>
          <div>
            <h2 className="text-[16px] font-semibold">{title}</h2>
            <p className="text-[13px] text-ink-muted">{what}</p>
          </div>
        </div>
        <div className="flex shrink-0 flex-col items-end gap-1">
          <Badge tone={configured ? "success" : "neutral"}>{t(configured ? "int.setup.on" : "int.setup.off")}</Badge>
          {source === "environment" && <span className="text-[11.5px] text-ink-subtle">{t("setup.fromEnvironment")}</span>}
        </div>
      </div>
      {children}
    </Card>
  );
}

function useSave(onSaved: (s: Settings) => void) {
  const { t } = useI18n();
  const { request } = useAuth();
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [done, setDone] = useState<string | null>(null);
  // The last save that the check turned down, which can be sent again without the check.
  const [unchecked, setUnchecked] = useState<{ section: string; body: Record<string, unknown> } | null>(null);
  const run = async (method: "PUT" | "DELETE", section: string, body?: Record<string, unknown>, message?: string) => {
    setBusy(true);
    setErrors({ fields: {} });
    setDone(null);
    setUnchecked(null);
    try {
      onSaved(await request<Settings>(`/api/v1/server/settings/${section}`, { method, body }));
      setDone(message ?? null);
      return true;
    } catch (e) {
      const f = toFormErrors(e);
      setErrors(f);
      if (method === "PUT" && body && !body.skip_check && Object.keys(f.fields).length > 0) setUnchecked({ section, body });
      return false;
    } finally {
      setBusy(false);
    }
  };
  const skipCheck = () =>
    unchecked ? run("PUT", unchecked.section, { ...unchecked.body, skip_check: true, test_to: undefined }, t("setup.savedUnchecked")) : Promise.resolve(false);
  return { busy, errors, setErrors, done, setDone, run, unchecked: !!unchecked, skipCheck };
}

/** While a save is being checked, and after the check turned it down: a way to save anyway. */
function CheckNote({ busy, unchecked, onSkip }: { busy: boolean; unchecked: boolean; onSkip: () => void }) {
  const { t } = useI18n();
  if (busy) return <p className="text-[12.5px] text-ink-muted" role="status">{t("setup.checking")}</p>;
  if (!unchecked) return null;
  return (
    <div className="flex flex-wrap items-center gap-2 text-[12.5px] text-ink-muted">
      <Button type="button" size="sm" variant="ghost" onClick={onSkip}>
        {t("setup.skipCheck")}
      </Button>
      <span>{t("setup.skipCheckHint")}</span>
    </div>
  );
}

function EmailCard({ settings, onSaved }: { settings: Settings; onSaved: (s: Settings) => void }) {
  const { t } = useI18n();
  const { me, request } = useAuth();
  const e = settings.email;
  const fromMatch = /^(.*?)\s*<([^>]+)>$/.exec(e.from);
  const [provider, setProvider] = useState<Provider>(providerFor(e.host));
  const [form, setForm] = useState({
    host: e.host ?? PROVIDERS.gmail.host,
    port: String(e.port ?? PROVIDERS.gmail.port),
    security: e.security ?? "ssl",
    username: e.username ?? "",
    password: "",
    from_name: e.configured ? (fromMatch?.[1] ?? "") : "",
    from_address: e.configured ? (fromMatch?.[2] ?? e.from) : "",
    test_to: me?.user.email ?? "",
  });
  const { busy, errors, done, run, setErrors, setDone, unchecked, skipCheck } = useSave(onSaved);
  const [testing, setTesting] = useState(false);
  const set = (k: keyof typeof form) => (ev: React.ChangeEvent<HTMLInputElement | HTMLSelectElement>) =>
    setForm((f) => ({ ...f, [k]: ev.target.value }));

  const pick = (p: Provider) => {
    setProvider(p);
    if (p !== "other") {
      const { host, port } = PROVIDERS[p];
      setForm((f) => ({ ...f, host, port: String(port), security: port === 465 ? "ssl" : "starttls" }));
    }
  };

  const submit = async (ev: FormEvent) => {
    ev.preventDefault();
    const username = form.username.trim();
    const ok = await run(
      "PUT",
      "email",
      {
        host: form.host.trim(),
        port: Number(form.port) || 0,
        security: form.security,
        username,
        password: form.password || undefined,
        from_name: form.from_name,
        // Hosted mailboxes only send as themselves; a custom server may allow another sender.
        from_address: (provider === "other" && form.from_address.trim()) || username,
        test_to: form.test_to.trim() || undefined,
      },
      form.test_to.trim() ? t("setup.email.savedTested", { to: form.test_to.trim() }) : t("setup.saved"),
    );
    if (ok) setForm((f) => ({ ...f, password: "" }));
  };
  const skip = async () => {
    if (await skipCheck()) setForm((f) => ({ ...f, password: "" }));
  };

  const sendTest = async () => {
    setTesting(true);
    setErrors({ fields: {} });
    setDone(null);
    try {
      await request("/api/v1/server/settings/email/test", { method: "POST", body: { to: form.test_to.trim() } });
      setDone(t("setup.email.testSent", { to: form.test_to.trim() }));
    } catch (err) {
      const f = toFormErrors(err);
      setErrors({ form: f.form ?? cap(f.fields.to ?? f.fields.test_to), fields: {} });
    } finally {
      setTesting(false);
    }
  };

  const err = (k: string) => cap(errors.fields[k]);
  // Errors for the server fields, which only "Other mail server" shows.
  const hiddenError = err("host") ?? err("port") ?? err("security") ?? err("from_address");
  return (
    <Section icon={Mail} title={t("int.svc.email.name")} what={t("setup.email.what")} configured={e.configured} source={e.source}>
      <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        {done && <Alert tone="success">{done}</Alert>}
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("setup.email.provider")} htmlFor="em-provider">
            <select id="em-provider" className={selectClass} value={provider} onChange={(ev) => pick(ev.target.value as Provider)}>
              {(Object.keys(PROVIDERS) as Provider[]).map((p) => (
                <option key={p} value={p}>
                  {t(`setup.email.p.${p}` as MessageKey)}
                </option>
              ))}
            </select>
          </Field>
          <Field label={t("setup.email.address")} htmlFor="em-user" error={err("username")} hint={t("setup.email.addressHint")}>
            <Input id="em-user" type="email" autoComplete="off" value={form.username} onChange={set("username")} invalid={!!errors.fields.username} />
          </Field>
          <Field
            label={t(provider === "gmail" || provider === "yahoo" || provider === "zoho" || provider === "zohoIn" ? "setup.email.appPassword" : "setup.email.password")}
            htmlFor="em-pass"
            error={err("password")}
            hint={e.configured ? t("setup.email.passwordKeep") : undefined}
          >
            <Input id="em-pass" type="password" autoComplete="new-password" value={form.password} onChange={set("password")} invalid={!!errors.fields.password} />
          </Field>
          <Field label={t("setup.email.fromName")} htmlFor="em-name" hint={t("setup.email.fromNameHint")}>
            <Input id="em-name" value={form.from_name} onChange={set("from_name")} />
          </Field>
        </div>
        {provider === "gmail" && (
          <Alert tone="info">
            {t("setup.email.gmailHint")}{" "}
            <a href="https://myaccount.google.com/apppasswords" target="_blank" rel="noreferrer" className="font-medium underline">
              myaccount.google.com/apppasswords
            </a>
          </Alert>
        )}
        {provider === "other" && (
          <div className="grid gap-4 sm:grid-cols-3">
            <Field label={t("setup.email.host")} htmlFor="em-host" error={err("host")}>
              <Input id="em-host" placeholder="smtp.example.com" value={form.host} onChange={set("host")} invalid={!!errors.fields.host} />
            </Field>
            <Field label={t("setup.email.port")} htmlFor="em-port" error={err("port")}>
              <Input id="em-port" inputMode="numeric" value={form.port} onChange={set("port")} invalid={!!errors.fields.port} />
            </Field>
            <Field label={t("setup.email.security")} htmlFor="em-sec">
              <select id="em-sec" className={selectClass} value={form.security} onChange={set("security")}>
                <option value="ssl">SSL/TLS (465)</option>
                <option value="starttls">STARTTLS (587)</option>
              </select>
            </Field>
            <Field label={t("setup.email.from")} htmlFor="em-from" error={err("from_address")} hint={t("setup.email.fromHint")}>
              <Input id="em-from" type="email" value={form.from_address} onChange={set("from_address")} invalid={!!errors.fields.from_address} />
            </Field>
          </div>
        )}
        {provider !== "other" && hiddenError && <Alert tone="danger">{hiddenError}</Alert>}
        <Field label={t("setup.email.testTo")} htmlFor="em-test" error={err("test_to")} hint={t("setup.email.testHint")} className="sm:max-w-sm">
          <Input id="em-test" type="email" value={form.test_to} onChange={set("test_to")} invalid={!!errors.fields.test_to} />
        </Field>
        <div className="flex flex-wrap gap-2">
          <Button type="submit" variant="primary" loading={busy}>
            {t(form.test_to.trim() ? "setup.email.saveTest" : "setup.save")}
          </Button>
          {e.configured && (
            <Button type="button" onClick={sendTest} loading={testing} disabled={!form.test_to.trim()}>
              {t("setup.email.sendTest")}
            </Button>
          )}
          {e.source === "app" && (
            <Button type="button" variant="ghost" onClick={() => void run("DELETE", "email", undefined, t("setup.removed"))} disabled={busy}>
              {t("setup.remove")}
            </Button>
          )}
        </div>
        <CheckNote busy={busy} unchecked={unchecked} onSkip={() => void skip()} />
      </form>
    </Section>
  );
}

function GoogleCard({ settings, onSaved }: { settings: Settings; onSaved: (s: Settings) => void }) {
  const { t } = useI18n();
  const g = settings.google;
  const [form, setForm] = useState({ client_id: g.client_id ?? "", client_secret: "" });
  const [copied, setCopied] = useState(false);
  const { busy, errors, done, run, unchecked, skipCheck } = useSave(onSaved);
  const submit = async (ev: FormEvent) => {
    ev.preventDefault();
    const ok = await run(
      "PUT",
      "google",
      { client_id: form.client_id.trim(), client_secret: form.client_secret.trim() || undefined },
      t("setup.google.saved"),
    );
    if (ok) setForm((f) => ({ ...f, client_secret: "" }));
  };
  const copy = async () => {
    await navigator.clipboard.writeText(g.redirect_url);
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  };
  return (
    <Section icon={KeyRound} title={t("int.svc.google_sign_in.name")} what={t("int.svc.google_sign_in.what")} configured={g.configured} source={g.source}>
      <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        {done && <Alert tone="success">{done}</Alert>}
        <ol className="flex list-decimal flex-col gap-1.5 pl-5 text-[13px] leading-relaxed text-ink-muted marker:text-ink-subtle">
          <li>
            {t("setup.google.step1")}{" "}
            <a href="https://console.cloud.google.com/apis/credentials" target="_blank" rel="noreferrer" className="font-medium text-accent hover:underline">
              console.cloud.google.com/apis/credentials
            </a>
          </li>
          <li>{t("setup.google.step2")}</li>
          <li>
            {t("setup.google.step3")}
            <div className="mt-1.5 flex items-center gap-2">
              <code className="min-w-0 flex-1 truncate rounded-md border border-border bg-surface-sunken px-2.5 py-1.5 font-mono text-[12.5px] text-ink">
                {g.redirect_url}
              </code>
              <Button type="button" size="sm" onClick={copy} aria-label={t("setup.copy")}>
                {copied ? <Check className="size-3.5" aria-hidden /> : <Copy className="size-3.5" aria-hidden />}
                {t(copied ? "setup.copied" : "setup.copy")}
              </Button>
            </div>
          </li>
          <li>{t("setup.google.step4")}</li>
        </ol>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("setup.google.clientId")} htmlFor="g-id" error={cap(errors.fields.client_id)}>
            <Input id="g-id" autoComplete="off" placeholder="123-abc.apps.googleusercontent.com" value={form.client_id} onChange={(ev) => setForm((f) => ({ ...f, client_id: ev.target.value }))} invalid={!!errors.fields.client_id} />
          </Field>
          <Field label={t("setup.google.clientSecret")} htmlFor="g-secret" error={cap(errors.fields.client_secret)} hint={g.source === "app" ? t("setup.keepSecret") : undefined}>
            <Input id="g-secret" type="password" autoComplete="new-password" value={form.client_secret} onChange={(ev) => setForm((f) => ({ ...f, client_secret: ev.target.value }))} invalid={!!errors.fields.client_secret} />
          </Field>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button type="submit" variant="primary" loading={busy}>
            {t("setup.save")}
          </Button>
          {g.source === "app" && (
            <Button type="button" variant="ghost" onClick={() => void run("DELETE", "google", undefined, t("setup.removed"))} disabled={busy}>
              {t("setup.remove")}
            </Button>
          )}
        </div>
        <CheckNote busy={busy} unchecked={unchecked} onSkip={() => void skipCheck().then((ok) => ok && setForm((f) => ({ ...f, client_secret: "" })))} />
        <details className="rounded-lg border border-border px-3 py-2 text-[13px] leading-relaxed text-ink-muted" open={g.configured}>
          <summary className="cursor-pointer font-medium text-ink">{t("setup.google.troubleTitle")}</summary>
          <ul className="mt-2 flex list-disc flex-col gap-1.5 pl-5 marker:text-ink-subtle">
            {(["trouble1", "trouble2", "trouble3", "trouble4", "trouble5"] as const).map((k) => (
              <li key={k}>{t(`setup.google.${k}`)}</li>
            ))}
          </ul>
        </details>
      </form>
    </Section>
  );
}

function AiCard({ settings, onSaved }: { settings: Settings; onSaved: (s: Settings) => void }) {
  const { t } = useI18n();
  const a = settings.ai;
  const [key, setKey] = useState("");
  const { busy, errors, done, run, unchecked, skipCheck } = useSave(onSaved);
  const submit = async (ev: FormEvent) => {
    ev.preventDefault();
    if (await run("PUT", "ai", { api_key: key.trim() }, t("setup.ai.saved"))) setKey("");
  };
  return (
    <Section icon={Sparkles} title={t("int.svc.ai.name")} what={t("int.svc.ai.what")} configured={a.configured} source={a.source}>
      <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        {done && <Alert tone="success">{done}</Alert>}
        {!a.service_connected && <Alert tone="info">{t("setup.ai.noService")}</Alert>}
        <p className="text-[13px] text-ink-muted">
          {t("setup.ai.how")}{" "}
          <a href="https://console.anthropic.com/settings/keys" target="_blank" rel="noreferrer" className="font-medium text-accent hover:underline">
            console.anthropic.com
          </a>
        </p>
        {a.key_hint && <p className="text-[13px]">{t("setup.ai.current", { hint: a.key_hint })}</p>}
        <Field label={t("setup.ai.key")} htmlFor="ai-key" error={cap(errors.fields.api_key)} className="sm:max-w-md">
          <Input id="ai-key" type="password" autoComplete="new-password" placeholder="sk-ant-…" value={key} onChange={(ev) => setKey(ev.target.value)} invalid={!!errors.fields.api_key} />
        </Field>
        <div className="flex flex-wrap gap-2">
          <Button type="submit" variant="primary" loading={busy} disabled={!key.trim()}>
            {t("setup.save")}
          </Button>
          {a.source === "app" && (
            <Button type="button" variant="ghost" onClick={() => void run("DELETE", "ai", undefined, t("setup.removed"))} disabled={busy}>
              {t("setup.remove")}
            </Button>
          )}
        </div>
        <CheckNote busy={busy} unchecked={unchecked} onSkip={() => void skipCheck().then((ok) => ok && setKey(""))} />
      </form>
    </Section>
  );
}
