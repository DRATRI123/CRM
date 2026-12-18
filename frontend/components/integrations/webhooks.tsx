"use client";

import Link from "next/link";
import { useCallback, useState } from "react";
import { ChevronRight, Plus, Webhook as WebhookIcon } from "lucide-react";

import { SecretReveal } from "@/components/integrations/secret";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, SkeletonRows } from "@/components/ui/page";
import type { CreatedWebhook, Webhook, WebhookList } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import type { MessageKey } from "@/lib/i18n/en";
import { deliveryTone, eventGroups } from "@/lib/integrations";
import { useResource } from "@/lib/use-resource";

export function WebhooksTab() {
  const { t, formatRelative } = useI18n();
  const { api } = useCompany();
  const fetcher = useCallback(() => api<WebhookList>("/api/v1/webhooks"), [api]);
  const { data, error, reload } = useResource(fetcher);
  const [creating, setCreating] = useState(false);

  return (
    <div className="space-y-4">
      <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <p className="max-w-2xl text-[13.5px] text-ink-muted">{t("int.webhooksIntro")}</p>
        <Button variant="primary" className="shrink-0 self-start sm:self-auto" onClick={() => setCreating(true)} disabled={!data}>
          <Plus className="size-4" aria-hidden />
          {t("int.newWebhook")}
        </Button>
      </div>
      {error ? (
        <Alert tone="danger">{t("int.loadFailed")}</Alert>
      ) : (
        <Card className="overflow-hidden">
          {!data ? (
            <SkeletonRows rows={3} />
          ) : data.items.length === 0 ? (
            <EmptyState icon={WebhookIcon} title={t("int.noWebhooks")} description={t("int.noWebhooksHint")} />
          ) : (
            <ul className="divide-y divide-border">
              {data.items.map((w) => (
                <li key={w.id}>
                  <Link
                    href={`/integrations/webhook?id=${w.id}`}
                    className="flex items-center gap-4 px-5 py-3.5 transition-colors hover:bg-surface-sunken/60"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-medium">{w.name}</span>
                        <WebhookState w={w} />
                      </div>
                      <p className="mt-0.5 truncate font-mono text-[12px] text-ink-subtle">{w.url}</p>
                      <p className="mt-1 text-[12.5px] text-ink-subtle">
                        {t("int.eventCount", { n: w.events.length })}
                        {w.last_delivery_at && (
                          <>
                            {" · "}
                            {t("int.lastDelivery", { when: formatRelative(new Date(w.last_delivery_at)) })}
                          </>
                        )}
                      </p>
                    </div>
                    {w.last_status && <Badge tone={deliveryTone(w.last_status)}>{t(`int.delivery.${w.last_status}`)}</Badge>}
                    <ChevronRight className="size-4 shrink-0 text-ink-subtle" aria-hidden />
                  </Link>
                </li>
              ))}
            </ul>
          )}
        </Card>
      )}
      <VerifyCard />
      {data && (
        <WebhookDialog
          open={creating}
          onClose={() => setCreating(false)}
          events={data.events}
          onSaved={() => void reload()}
        />
      )}
    </div>
  );
}

export function WebhookState({ w }: { w: Webhook }) {
  const { t } = useI18n();
  if (!w.is_active) return <Badge tone={w.disabled_reason ? "danger" : "neutral"}>{w.disabled_reason ? t("int.autoDisabled") : t("int.paused")}</Badge>;
  if (w.failure_streak > 0) return <Badge tone="warning">{t("int.failing", { n: w.failure_streak })}</Badge>;
  return <Badge tone="success">{t("int.active")}</Badge>;
}

function VerifyCard() {
  const { t } = useI18n();
  return (
    <Card className="p-5">
      <h3 className="text-[14px] font-semibold">{t("int.verifyTitle")}</h3>
      <p className="mt-1 text-[13px] text-ink-muted">{t("int.verifyBody")}</p>
      <pre className="mt-3 overflow-x-auto rounded-md bg-surface-sunken px-3 py-2.5 font-mono text-[12px] leading-relaxed">
        {`import hashlib, hmac, time

def verify(secret: str, header: str, body: bytes, tolerance=300) -> bool:
    parts = dict(p.split("=", 1) for p in header.split(","))
    ts, sig = parts["t"], parts["v1"]
    if abs(time.time() - int(ts)) > tolerance:
        return False
    signed = ts.encode() + b"." + body
    expected = hmac.new(secret.encode(), signed, hashlib.sha256).hexdigest()
    return hmac.compare_digest(expected, sig)

# verify(SECRET, request.headers["X-Ledger-Signature"], request.body)`}
      </pre>
    </Card>
  );
}

/** Create a webhook, or edit one (`webhook` set). */
export function WebhookDialog({
  open,
  onClose,
  events,
  webhook,
  onSaved,
}: {
  open: boolean;
  onClose: () => void;
  events: string[];
  webhook?: Webhook;
  onSaved: (w: Webhook) => void;
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [name, setName] = useState(webhook?.name ?? "");
  const [url, setUrl] = useState(webhook?.url ?? "");
  const [selected, setSelected] = useState<Set<string>>(new Set(webhook?.events ?? []));
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const [secret, setSecret] = useState<string | null>(null);

  const reset = () => {
    setName(webhook?.name ?? "");
    setUrl(webhook?.url ?? "");
    setSelected(new Set(webhook?.events ?? []));
    setErrors({ fields: {} });
    setSecret(null);
  };
  const close = () => {
    onClose();
    window.setTimeout(reset, 200);
  };

  const toggle = (e: string, on: boolean) =>
    setSelected((s) => {
      const n = new Set(s);
      if (on) n.add(e);
      else n.delete(e);
      return n;
    });

  const submit = async () => {
    setBusy(true);
    setErrors({ fields: {} });
    const body = { name, url, events: events.filter((e) => selected.has(e)) };
    try {
      if (webhook) {
        const w = await api<Webhook>(`/api/v1/webhooks/${webhook.id}`, { method: "PATCH", body });
        onSaved(w);
        close();
      } else {
        const r = await api<CreatedWebhook>("/api/v1/webhooks", { method: "POST", body });
        onSaved(r.webhook);
        setSecret(r.secret);
      }
    } catch (e) {
      setErrors(toFormErrors(e, t("int.saveFailed")));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={close}
      side
      title={secret ? t("int.webhookCreated") : webhook ? t("int.editWebhook") : t("int.newWebhook")}
      description={secret ? undefined : t("int.webhookDialogHint")}
      footer={
        secret ? (
          <Button variant="primary" onClick={close}>
            {t("int.done")}
          </Button>
        ) : (
          <>
            <Button variant="ghost" onClick={close}>
              {t("common.cancel")}
            </Button>
            <Button
              variant="primary"
              onClick={() => void submit()}
              disabled={busy || !name.trim() || !url.trim() || selected.size === 0}
            >
              {webhook ? t("int.save") : t("int.create")}
            </Button>
          </>
        )
      }
    >
      {secret ? (
        <SecretReveal value={secret} label={t("int.signingSecret")} />
      ) : (
        <form
          className="space-y-4"
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          {errors.form && <Alert tone="danger">{errors.form}</Alert>}
          <Field label={t("int.webhookName")} htmlFor="wh-name" error={fieldMessage(t("int.webhookName"), errors.fields.name)}>
            <Input id="wh-name" value={name} maxLength={80} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field label={t("int.endpointUrl")} htmlFor="wh-url" error={fieldMessage(t("int.endpointUrl"), errors.fields.url)} hint={t("int.endpointHint")}>
            <Input
              id="wh-url"
              type="url"
              inputMode="url"
              placeholder="https://example.com/hooks/ledger"
              value={url}
              onChange={(e) => setUrl(e.target.value)}
            />
          </Field>
          <fieldset>
            <legend className="mb-1 text-[13px] font-medium">{t("int.events")}</legend>
            {errors.fields.events && <p className="mb-1 text-[12.5px] text-danger">{errors.fields.events}</p>}
            <div className="space-y-3">
              {eventGroups(events).map((g) => {
                const all = g.events.every((e) => selected.has(e));
                return (
                  <div key={g.entity} className="rounded-lg border border-border p-3">
                    <label className="flex items-center gap-2 text-[13.5px] font-medium">
                      <input
                        type="checkbox"
                        className="size-4 accent-[var(--accent)]"
                        checked={all}
                        onChange={(e) => g.events.forEach((ev) => toggle(ev, e.target.checked))}
                      />
                      {t(`int.entity.${g.entity}` as MessageKey)}
                    </label>
                    <div className="mt-2 grid grid-cols-1 gap-1.5 pl-6 sm:grid-cols-2">
                      {g.events.map((ev) => (
                        <label key={ev} className="flex items-center gap-2 text-[13px] text-ink-muted">
                          <input
                            type="checkbox"
                            className="size-4 accent-[var(--accent)]"
                            checked={selected.has(ev)}
                            onChange={(e) => toggle(ev, e.target.checked)}
                          />
                          <code className="font-mono text-[12px]">{ev}</code>
                        </label>
                      ))}
                    </div>
                  </div>
                );
              })}
            </div>
          </fieldset>
        </form>
      )}
    </Dialog>
  );
}
