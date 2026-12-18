"use client";

import { useCallback, useState } from "react";
import { MessageSquare, Smartphone } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { MessageChannel, MessagingProvider } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { actionError, fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

const CHANNELS: MessageChannel[] = ["sms", "whatsapp"];

export function MessagingTab() {
  const { t } = useI18n();
  const { api } = useCompany();
  const fetcher = useCallback(() => api<MessagingProvider[]>("/api/v1/messaging/providers"), [api]);
  const { data, error, reload } = useResource(fetcher);
  const [editing, setEditing] = useState<MessageChannel | null>(null);
  const [testing, setTesting] = useState<MessageChannel | null>(null);
  const [removing, setRemoving] = useState<MessageChannel | null>(null);
  const [busy, setBusy] = useState(false);
  const [removeError, setRemoveError] = useState<string>();

  if (error) return <Alert tone="danger">{t("int.loadFailed")}</Alert>;

  return (
    <div className="space-y-4">
      <p className="max-w-2xl text-[13.5px] text-ink-muted">{t("int.messagingIntro")}</p>
      <div className="grid gap-4 lg:grid-cols-2">
        {CHANNELS.map((ch) => {
          const p = data?.find((x) => x.channel === ch);
          const Icon = ch === "sms" ? Smartphone : MessageSquare;
          return (
            <Card key={ch} className="flex flex-col p-5" data-testid={`provider-${ch}`}>
              <div className="flex items-start gap-3">
                <span className="grid size-9 shrink-0 place-items-center rounded-lg bg-accent-soft text-accent">
                  <Icon className="size-[18px]" aria-hidden />
                </span>
                <div className="min-w-0 flex-1">
                  <h3 className="text-[15px] font-semibold">{t(`int.channel.${ch}`)}</h3>
                  {!data ? null : p ? (
                    <p className="mt-0.5 text-[13px] text-ink-muted">
                      {p.label} · {t(`int.provider.${p.provider}`)}
                    </p>
                  ) : (
                    <p className="mt-0.5 text-[13px] text-ink-muted">{t("int.notConnected")}</p>
                  )}
                </div>
                {p && (
                  <Badge tone={!p.is_active ? "neutral" : p.last_test_ok === false ? "danger" : p.last_test_ok ? "success" : "info"}>
                    {!p.is_active
                      ? t("int.paused")
                      : p.last_test_ok === false
                        ? t("int.testFailed")
                        : p.last_test_ok
                          ? t("int.working")
                          : t("int.untested")}
                  </Badge>
                )}
              </div>
              {!data ? (
                <SkeletonRows rows={1} />
              ) : (
                <>
                  {p && (
                    <dl className="mt-4 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-[12.5px]">
                      {p.settings.account_sid && (
                        <>
                          <dt className="text-ink-subtle">{t("int.accountSid")}</dt>
                          <dd className="truncate font-mono">{p.settings.account_sid}</dd>
                        </>
                      )}
                      {p.settings.from && (
                        <>
                          <dt className="text-ink-subtle">{t("int.from")}</dt>
                          <dd className="truncate font-mono">{p.settings.from}</dd>
                        </>
                      )}
                      {p.settings.phone_number_id && (
                        <>
                          <dt className="text-ink-subtle">{t("int.phoneNumberId")}</dt>
                          <dd className="truncate font-mono">{p.settings.phone_number_id}</dd>
                        </>
                      )}
                    </dl>
                  )}
                  {p?.last_test_ok === false && p.last_error && (
                    <p className="mt-3 rounded-md bg-danger-soft px-3 py-2 text-[12.5px] text-danger">{p.last_error}</p>
                  )}
                  <div className="mt-auto flex flex-wrap gap-2 pt-4">
                    <Button variant={p ? "secondary" : "primary"} size="sm" onClick={() => setEditing(ch)}>
                      {p ? t("int.edit") : t("int.connect")}
                    </Button>
                    {p && (
                      <>
                        <Button variant="secondary" size="sm" onClick={() => setTesting(ch)} disabled={!p.is_active}>
                          {t("int.sendTest")}
                        </Button>
                        <Button variant="ghost" size="sm" className="text-danger" onClick={() => setRemoving(ch)}>
                          {t("int.disconnect")}
                        </Button>
                      </>
                    )}
                  </div>
                </>
              )}
            </Card>
          );
        })}
      </div>
      {editing && (
        <ProviderDialog
          key={editing}
          channel={editing}
          existing={data?.find((x) => x.channel === editing)}
          onClose={() => setEditing(null)}
          onSaved={() => void reload()}
        />
      )}
      {testing && <TestDialog key={testing} channel={testing} onClose={() => setTesting(null)} onDone={() => void reload()} />}
      <ConfirmDialog
        open={!!removing}
        onClose={() => {
          setRemoving(null);
          setRemoveError(undefined);
        }}
        title={t("int.disconnectTitle", { channel: removing ? t(`int.channel.${removing}`) : "" })}
        description={t("int.disconnectBody")}
        confirmLabel={t("int.disconnect")}
        busy={busy}
        error={removeError}
        onConfirm={async () => {
          if (!removing) return;
          setBusy(true);
          try {
            await api(`/api/v1/messaging/providers/${removing}`, { method: "DELETE" });
            setRemoving(null);
            void reload();
          } catch (e) {
            setRemoveError(actionError(e, t("int.saveFailed")));
          } finally {
            setBusy(false);
          }
        }}
      />
    </div>
  );
}

function ProviderDialog({
  channel,
  existing,
  onClose,
  onSaved,
}: {
  channel: MessageChannel;
  existing?: MessagingProvider;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [provider, setProvider] = useState<MessagingProvider["provider"]>(existing?.provider ?? "twilio");
  const [label, setLabel] = useState(existing?.label ?? "");
  const [accountSid, setAccountSid] = useState(existing?.settings.account_sid ?? "");
  const [from, setFrom] = useState(existing?.settings.from ?? "");
  const [phoneNumberId, setPhoneNumberId] = useState(existing?.settings.phone_number_id ?? "");
  const [secret, setSecret] = useState("");
  const [active, setActive] = useState(existing?.is_active ?? true);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const keepSecret = !!existing && existing.provider === provider;

  const submit = async () => {
    setBusy(true);
    setErrors({ fields: {} });
    const settings = provider === "twilio" ? { account_sid: accountSid.trim(), from: from.trim() } : { phone_number_id: phoneNumberId.trim() };
    try {
      await api(`/api/v1/messaging/providers/${channel}`, {
        method: "PUT",
        body: { provider, label, settings, secret: secret || undefined, is_active: active },
      });
      onSaved();
      onClose();
    } catch (e) {
      setErrors(toFormErrors(e, t("int.saveFailed")));
    } finally {
      setBusy(false);
    }
  };

  const err = (k: string, label: string) => fieldMessage(label, errors.fields[k] ?? errors.fields[`settings.${k}`]);

  return (
    <Dialog
      open
      side
      onClose={onClose}
      title={t("int.connectTitle", { channel: t(`int.channel.${channel}`) })}
      description={t("int.connectHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={() => void submit()} disabled={busy}>
            {t("int.save")}
          </Button>
        </>
      }
    >
      <form
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        <Field label={t("int.providerLabel")} htmlFor="pv-provider">
          <Select
            id="pv-provider"
            value={provider}
            onChange={(e) => setProvider(e.target.value as MessagingProvider["provider"])}
          >
            <option value="twilio">{t("int.provider.twilio")}</option>
            {channel === "whatsapp" && <option value="meta_whatsapp">{t("int.provider.meta_whatsapp")}</option>}
          </Select>
        </Field>
        <Field label={t("int.label")} htmlFor="pv-label" error={err("label", t("int.label"))} hint={t("int.labelHint")}>
          <Input id="pv-label" value={label} maxLength={80} onChange={(e) => setLabel(e.target.value)} />
        </Field>
        {provider === "twilio" ? (
          <>
            <Field label={t("int.accountSid")} htmlFor="pv-sid" error={err("account_sid", t("int.accountSid"))}>
              <Input
                id="pv-sid"
                className="font-mono"
                autoComplete="off"
                placeholder="AC…"
                value={accountSid}
                onChange={(e) => setAccountSid(e.target.value)}
              />
            </Field>
            <Field label={t("int.from")} htmlFor="pv-from" error={err("from", t("int.from"))} hint={t("int.fromHint")}>
              <Input id="pv-from" className="font-mono" placeholder="+14155550100" value={from} onChange={(e) => setFrom(e.target.value)} />
            </Field>
          </>
        ) : (
          <Field label={t("int.phoneNumberId")} htmlFor="pv-pnid" error={err("phone_number_id", t("int.phoneNumberId"))}>
            <Input id="pv-pnid" className="font-mono" inputMode="numeric" value={phoneNumberId} onChange={(e) => setPhoneNumberId(e.target.value)} />
          </Field>
        )}
        <Field
          label={provider === "twilio" ? t("int.authToken") : t("int.accessToken")}
          htmlFor="pv-secret"
          error={err("secret", t("int.authToken"))}
          hint={keepSecret ? t("int.secretKeep") : t("int.secretStored")}
        >
          <Input id="pv-secret" type="password" autoComplete="new-password" value={secret} onChange={(e) => setSecret(e.target.value)} />
        </Field>
        <label className="flex items-center gap-2 text-[13.5px]">
          <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={active} onChange={(e) => setActive(e.target.checked)} />
          {t("int.providerActive")}
        </label>
      </form>
    </Dialog>
  );
}

function TestDialog({ channel, onClose, onDone }: { channel: MessageChannel; onClose: () => void; onDone: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [to, setTo] = useState("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ ok: boolean; error: string | null } | null>(null);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });

  const submit = async () => {
    setBusy(true);
    setErrors({ fields: {} });
    setResult(null);
    try {
      const r = await api<{ ok: boolean; error: string | null }>(`/api/v1/messaging/providers/${channel}/test`, {
        method: "POST",
        body: { to },
      });
      setResult(r);
      onDone();
    } catch (e) {
      setErrors(toFormErrors(e, t("int.saveFailed")));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open
      onClose={onClose}
      title={t("int.sendTest")}
      description={t("int.testHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("int.close")}
          </Button>
          <Button variant="primary" onClick={() => void submit()} disabled={busy || !to.trim()}>
            {t("int.send")}
          </Button>
        </>
      }
    >
      <form
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        {result && (
          <Alert tone={result.ok ? "success" : "danger"}>{result.ok ? t("int.testSent") : (result.error ?? t("int.testFailed"))}</Alert>
        )}
        <Field label={t("int.yourNumber")} htmlFor="test-to" error={fieldMessage(t("int.yourNumber"), errors.fields.to)}>
          <Input id="test-to" type="tel" placeholder="+919800000000" value={to} onChange={(e) => setTo(e.target.value)} autoFocus />
        </Field>
      </form>
    </Dialog>
  );
}
