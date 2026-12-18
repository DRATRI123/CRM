"use client";

import Link from "next/link";
import { Suspense, useCallback, useState } from "react";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowLeft, ChevronDown, ChevronRight, RefreshCw, Send } from "lucide-react";

import { SecretReveal } from "@/components/integrations/secret";
import { WebhookDialog, WebhookState } from "@/components/integrations/webhooks";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert } from "@/components/ui/field";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Tabs } from "@/components/ui/tabs";
import { ApiError, type WebhookDelivery, type WebhookDetail, type WebhookList } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { actionError } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { deliveryTone } from "@/lib/integrations";
import { useResource } from "@/lib/use-resource";

type Filter = "all" | "failed" | "pending";

export default function WebhookPage() {
  return (
    <Suspense fallback={null}>
      <Detail />
    </Suspense>
  );
}

function Detail() {
  const { t } = useI18n();
  const { api } = useCompany();
  const router = useRouter();
  const id = useSearchParams().get("id") ?? "";
  const [filter, setFilter] = useState<Filter>("all");
  const fetcher = useCallback(
    () => api<WebhookDetail>(`/api/v1/webhooks/${id}${filter === "all" ? "" : `?status=${filter}`}`),
    [api, id, filter],
  );
  const { data, error, reload, setData } = useResource(id ? fetcher : null);
  const eventsFetcher = useCallback(() => api<WebhookList>("/api/v1/webhooks"), [api]);
  const { data: list } = useResource(eventsFetcher);

  const [editing, setEditing] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [rotating, setRotating] = useState(false);
  const [secret, setSecret] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [actionErr, setActionErr] = useState<string>();
  const [notice, setNotice] = useState<string>();
  const [loadingMore, setLoadingMore] = useState(false);

  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    setActionErr(undefined);
    setNotice(undefined);
    try {
      await fn();
    } catch (e) {
      setActionErr(actionError(e, t("int.saveFailed")));
    } finally {
      setBusy(false);
    }
  };

  const more = async () => {
    if (!data?.next) return;
    setLoadingMore(true);
    try {
      const q = new URLSearchParams({ before: data.next });
      if (filter !== "all") q.set("status", filter);
      const page = await api<WebhookDetail>(`/api/v1/webhooks/${id}?${q}`);
      setData((d) => (d ? { ...d, deliveries: [...d.deliveries, ...page.deliveries], next: page.next } : d));
    } catch (e) {
      setActionErr(actionError(e, t("int.loadFailed")));
    } finally {
      setLoadingMore(false);
    }
  };

  if (error) {
    const missing = error instanceof ApiError && error.status === 404;
    return (
      <div className="space-y-4">
        <BackLink />
        <Alert tone="danger">{missing ? t("int.webhookMissing") : t("int.loadFailed")}</Alert>
      </div>
    );
  }
  if (!data) return <SkeletonRows rows={6} />;
  const w = data.webhook;

  return (
    <div className="space-y-6">
      <BackLink />
      <PageHeader
        eyebrow={t("int.tab.webhooks")}
        title={w.name}
        description={w.url}
        actions={
          <div className="flex flex-wrap gap-2">
            <Button
              variant="secondary"
              disabled={busy || !w.is_active}
              onClick={() =>
                void run(async () => {
                  await api(`/api/v1/webhooks/${w.id}/test`, { method: "POST" });
                  setNotice(t("int.testQueued"));
                  await reload();
                })
              }
            >
              <Send className="size-4" aria-hidden />
              {t("int.sendTest")}
            </Button>
            <Button variant="secondary" onClick={() => setEditing(true)} disabled={!list}>
              {t("int.edit")}
            </Button>
          </div>
        }
      />
      {actionErr && <Alert tone="danger">{actionErr}</Alert>}
      {notice && <Alert tone="success">{notice}</Alert>}
      {w.disabled_reason && <Alert tone="danger">{t("int.disabledBecause", { reason: w.disabled_reason })}</Alert>}

      <div className="grid gap-4 lg:grid-cols-3">
        <Card className="p-5 lg:col-span-2">
          <div className="flex items-center justify-between gap-3">
            <h2 className="text-[14px] font-semibold">{t("int.events")}</h2>
            <WebhookState w={w} />
          </div>
          <div className="mt-3 flex flex-wrap gap-1.5">
            {w.events.map((e) => (
              <code key={e} className="rounded bg-surface-sunken px-2 py-0.5 font-mono text-[12px]">
                {e}
              </code>
            ))}
          </div>
        </Card>
        <Card className="space-y-3 p-5">
          <h2 className="text-[14px] font-semibold">{t("int.controls")}</h2>
          <label className="flex items-center gap-2 text-[13.5px]">
            <input
              type="checkbox"
              className="size-4 accent-[var(--accent)]"
              checked={w.is_active}
              disabled={busy}
              onChange={(e) =>
                void run(async () => {
                  const updated = await api<WebhookDetail["webhook"]>(`/api/v1/webhooks/${w.id}`, {
                    method: "PATCH",
                    body: { is_active: e.target.checked },
                  });
                  setData((d) => (d ? { ...d, webhook: updated } : d));
                })
              }
            />
            {t("int.deliverEvents")}
          </label>
          <div className="flex flex-wrap gap-2">
            <Button variant="secondary" size="sm" onClick={() => setRotating(true)}>
              <RefreshCw className="size-3.5" aria-hidden />
              {t("int.rotateSecret")}
            </Button>
            <Button variant="ghost" size="sm" className="text-danger" onClick={() => setDeleting(true)}>
              {t("int.delete")}
            </Button>
          </div>
        </Card>
      </div>

      <section className="space-y-3">
        <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
          <h2 className="text-[15px] font-semibold">{t("int.deliveries")}</h2>
          <Tabs<Filter>
            label={t("int.deliveries")}
            value={filter}
            onChange={setFilter}
            items={[
              { key: "all", label: t("int.filter.all") },
              { key: "failed", label: t("int.filter.failed") },
              { key: "pending", label: t("int.filter.pending") },
            ]}
          />
        </div>
        <Card className="overflow-hidden">
          {data.deliveries.length === 0 ? (
            <EmptyState icon={Send} title={t("int.noDeliveries")} description={t("int.noDeliveriesHint")} />
          ) : (
            <ul className="divide-y divide-border">
              {data.deliveries.map((d) => (
                <DeliveryRow
                  key={d.id}
                  d={d}
                  busy={busy}
                  onRedeliver={() =>
                    void run(async () => {
                      await api(`/api/v1/webhooks/${w.id}/deliveries/${d.id}/redeliver`, { method: "POST" });
                      setNotice(t("int.redeliverQueued"));
                      await reload();
                    })
                  }
                />
              ))}
            </ul>
          )}
        </Card>
        {data.next && (
          <div className="flex justify-center">
            <Button variant="secondary" onClick={() => void more()} disabled={loadingMore}>
              {t("int.olderDeliveries")}
            </Button>
          </div>
        )}
      </section>

      {editing && list && (
        <WebhookDialog
          open
          webhook={w}
          events={list.events}
          onClose={() => setEditing(false)}
          onSaved={(updated) => setData((d) => (d ? { ...d, webhook: updated } : d))}
        />
      )}
      <ConfirmDialog
        open={rotating}
        onClose={() => setRotating(false)}
        title={t("int.rotateTitle")}
        description={t("int.rotateBody")}
        confirmLabel={t("int.rotateSecret")}
        busy={busy}
        onConfirm={() =>
          void run(async () => {
            const r = await api<{ secret: string }>(`/api/v1/webhooks/${w.id}/rotate-secret`, { method: "POST" });
            setRotating(false);
            setSecret(r.secret);
          })
        }
      />
      <Dialog
        open={!!secret}
        onClose={() => setSecret(null)}
        title={t("int.newSecret")}
        footer={
          <Button variant="primary" onClick={() => setSecret(null)}>
            {t("int.done")}
          </Button>
        }
      >
        {secret && <SecretReveal value={secret} label={t("int.signingSecret")} />}
      </Dialog>
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        title={t("int.deleteWebhookTitle", { name: w.name })}
        description={t("int.deleteWebhookBody")}
        confirmLabel={t("int.delete")}
        busy={busy}
        error={actionErr}
        onConfirm={() =>
          void run(async () => {
            await api(`/api/v1/webhooks/${w.id}`, { method: "DELETE" });
            router.replace("/integrations?tab=webhooks");
          })
        }
      />
    </div>
  );
}

function BackLink() {
  const { t } = useI18n();
  return (
    <Link href="/integrations?tab=webhooks" className="inline-flex items-center gap-1.5 text-[13px] text-ink-muted hover:text-ink">
      <ArrowLeft className="size-4" aria-hidden />
      {t("int.tab.webhooks")}
    </Link>
  );
}

function DeliveryRow({ d, busy, onRedeliver }: { d: WebhookDelivery; busy: boolean; onRedeliver: () => void }) {
  const { t, formatDateTime, formatRelative } = useI18n();
  const [open, setOpen] = useState(false);
  return (
    <li>
      <div className="flex flex-col gap-2 px-5 py-3 sm:flex-row sm:items-center sm:gap-4">
        <button
          type="button"
          className="flex min-w-0 flex-1 items-start gap-2 text-left"
          aria-expanded={open}
          onClick={() => setOpen((o) => !o)}
        >
          {open ? <ChevronDown className="mt-0.5 size-4 shrink-0 text-ink-subtle" aria-hidden /> : <ChevronRight className="mt-0.5 size-4 shrink-0 text-ink-subtle" aria-hidden />}
          <span className="min-w-0">
            <span className="flex flex-wrap items-center gap-2">
              <code className="font-mono text-[12.5px] font-medium">{d.event}</code>
              <Badge tone={deliveryTone(d.status)}>{t(`int.delivery.${d.status}`)}</Badge>
              {d.last_status_code !== null && <span className="font-mono text-[12px] text-ink-subtle">HTTP {d.last_status_code}</span>}
            </span>
            <span className="mt-0.5 block text-[12.5px] text-ink-subtle">
              <time dateTime={d.created_at} title={formatDateTime(new Date(d.created_at))}>
                {formatRelative(new Date(d.created_at))}
              </time>
              {" · "}
              {t("int.attempts", { n: d.attempts })}
              {d.duration_ms !== null && ` · ${d.duration_ms} ms`}
              {d.status === "pending" && d.attempts > 0 && ` · ${t("int.nextTry", { when: formatRelative(new Date(d.next_attempt_at)) })}`}
            </span>
            {d.last_error && <span className="mt-0.5 block truncate text-[12.5px] text-danger">{d.last_error}</span>}
          </span>
        </button>
        {(d.status === "failed" || d.status === "succeeded") && (
          <Button variant="ghost" size="sm" className="self-start sm:self-auto" onClick={onRedeliver} disabled={busy}>
            {t("int.redeliver")}
          </Button>
        )}
      </div>
      {open && (
        <pre className="mx-5 mb-3 max-h-80 overflow-auto rounded-md bg-surface-sunken px-3 py-2.5 font-mono text-[12px] leading-relaxed">
          {JSON.stringify(d.payload, null, 2)}
        </pre>
      )}
    </li>
  );
}
