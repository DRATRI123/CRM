"use client";

import { useState } from "react";
import { CloudDownload, CloudOff, GitMerge, RefreshCw, RotateCcw, Trash2, Wifi, WifiOff } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardBody, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert } from "@/components/ui/field";
import { EmptyState, PageHeader } from "@/components/ui/page";
import { useCompany } from "@/lib/company";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { useOffline } from "@/lib/offline/context";
import { downloadForOffline } from "@/lib/offline/download";
import type { OutboxEntry } from "@/lib/offline/engine";
import { fieldLabel, isCrmPath, showValue } from "@/lib/offline/format";

function ConflictDialog({ entry, onClose }: { entry: OutboxEntry | null; onClose: () => void }) {
  const { t } = useI18n();
  const { engine, sync } = useOffline();
  const [choices, setChoices] = useState<Record<string, "mine" | "theirs">>({});
  const [busy, setBusy] = useState(false);
  const conflicts = entry?.conflict?.merge.conflicts ?? [];
  const all = (c: "mine" | "theirs") => setChoices(Object.fromEntries(conflicts.map((x) => [x.field, c])));
  const complete = conflicts.every((c) => choices[c.field]);
  const crm = entry ? isCrmPath(entry.path) : false;

  const apply = async () => {
    if (!entry || !engine) return;
    setBusy(true);
    try {
      await engine.resolveConflict(entry.id, choices);
      await sync();
      setChoices({});
      onClose();
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={!!entry}
      onClose={onClose}
      title={t("offline.conflict.title")}
      description={entry ? t("offline.conflict.hint", { what: entry.label }) : undefined}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={apply} loading={busy} disabled={!complete}>
            {t("offline.conflict.apply")}
          </Button>
        </>
      }
    >
      <div className="mb-3 flex flex-wrap gap-2">
        <Button size="sm" variant="secondary" onClick={() => all("mine")}>
          {t("offline.conflict.allMine")}
        </Button>
        <Button size="sm" variant="secondary" onClick={() => all("theirs")}>
          {t("offline.conflict.allTheirs")}
        </Button>
      </div>
      <ul className="flex flex-col gap-3">
        {conflicts.map((c) => (
          <li key={c.field} className="rounded-lg border border-border p-3">
            <fieldset className="grid gap-2 sm:grid-cols-2">
              <legend className="mb-2 text-[13px] font-medium sm:col-span-2">{fieldLabel(c.field, t, crm)}</legend>
              {(["mine", "theirs"] as const).map((side) => (
                <label
                  key={side}
                  className="flex cursor-pointer items-start gap-2 rounded-md border border-border px-3 py-2 text-[13px] has-[:checked]:border-accent has-[:checked]:bg-accent-soft"
                >
                  <input
                    type="radio"
                    name={`c-${c.field}`}
                    className="mt-0.5 size-4 accent-[var(--accent)]"
                    checked={choices[c.field] === side}
                    onChange={() => setChoices((x) => ({ ...x, [c.field]: side }))}
                  />
                  <span className="min-w-0">
                    <span className="block text-[11.5px] text-ink-subtle">
                      {side === "mine" ? t("offline.conflict.mine") : t("offline.conflict.theirs")}
                    </span>
                    <span className="block break-words">{showValue(side === "mine" ? c.mine : c.theirs)}</span>
                  </span>
                </label>
              ))}
            </fieldset>
          </li>
        ))}
      </ul>
    </Dialog>
  );
}

const STATUS: Record<OutboxEntry["status"], { tone: "neutral" | "warning" | "danger"; key: MessageKey }> = {
  pending: { tone: "neutral", key: "offline.status.pending" },
  conflict: { tone: "warning", key: "offline.status.conflict" },
  failed: { tone: "danger", key: "offline.status.failed" },
};

export default function OfflinePage() {
  const { t, formatRelative } = useI18n();
  const { api, active, can } = useCompany();
  const { engine, enabled, reachable, entries, pending, syncing, lastSync, lastDownload, setEnabled, sync } = useOffline();
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number }>();
  const [message, setMessage] = useState<{ tone: "success" | "danger" | "info"; text: string }>();
  const [resolving, setResolving] = useState<OutboxEntry | null>(null);
  const [discarding, setDiscarding] = useState<OutboxEntry | null>(null);
  const [turningOff, setTurningOff] = useState(false);

  const toggle = async (on: boolean) => {
    setMessage(undefined);
    if (!on) {
      setTurningOff(true);
      return;
    }
    await setEnabled(true);
    // Ask the browser not to clear saved data when space runs low.
    await navigator.storage?.persist?.().catch(() => false);
  };

  const download = async () => {
    if (!engine || !active) return;
    setBusy(true);
    setMessage(undefined);
    try {
      const summary = await downloadForOffline((p) => api(p), can, (done, total) => setProgress({ done, total }));
      await engine.setMeta("lastDownload", summary);
      setMessage(
        summary.failed
          ? { tone: "danger", text: t("offline.download.partial", { n: summary.failed }) }
          : { tone: "success", text: t("offline.download.done") },
      );
    } finally {
      setBusy(false);
      setProgress(undefined);
    }
  };

  const syncNow = async () => {
    setMessage(undefined);
    const r = await sync();
    if (!r) return;
    if (r.offline) setMessage({ tone: "danger", text: t("offline.sync.unreachable") });
    else if (r.conflicts || r.failed) setMessage({ tone: "info", text: t("offline.sync.attention", { n: r.conflicts + r.failed }) });
    else setMessage({ tone: "success", text: t("offline.sync.done", { n: r.sent }) });
  };

  return (
    <div className="flex max-w-3xl flex-col gap-6">
      <PageHeader
        title={t("offline.title")}
        description={t("offline.subtitle")}
        actions={
          <Badge tone={reachable ? "success" : "warning"} className="gap-1.5">
            {reachable ? <Wifi className="size-3.5" aria-hidden /> : <WifiOff className="size-3.5" aria-hidden />}
            {reachable ? t("offline.online") : t("offline.offline")}
          </Badge>
        }
      />
      {message && <Alert tone={message.tone}>{message.text}</Alert>}

      <Card>
        <CardHeader>
          <div>
            <CardTitle>{t("offline.device.title")}</CardTitle>
            <CardDescription>{t("offline.device.hint")}</CardDescription>
          </div>
        </CardHeader>
        <CardBody className="flex flex-col gap-4">
          <label className="flex cursor-pointer items-start gap-3">
            <input
              type="checkbox"
              className="mt-0.5 size-4 accent-[var(--accent)]"
              checked={enabled}
              onChange={(e) => void toggle(e.target.checked)}
              disabled={!engine}
            />
            <span>
              <span className="block text-[13.5px] font-medium">{t("offline.device.toggle")}</span>
              <span className="block text-[12.5px] text-ink-subtle">{t("offline.device.toggleHint")}</span>
            </span>
          </label>
          {enabled && (
            <div className="flex flex-col gap-3 border-t border-border pt-4 sm:flex-row sm:items-center sm:justify-between">
              <div className="text-[13px] text-ink-muted">
                {lastDownload
                  ? t("offline.download.last", {
                      when: formatRelative(new Date(lastDownload.at)),
                      leads: lastDownload.leads,
                      customers: lastDownload.customers,
                      tasks: lastDownload.tasks,
                    })
                  : t("offline.download.never")}
                {progress && <span className="ml-2 tabular-nums">{t("offline.download.progress", { done: progress.done, total: progress.total })}</span>}
              </div>
              <Button onClick={download} loading={busy} disabled={!reachable || !active}>
                <CloudDownload className="size-4" aria-hidden />
                {t("offline.download.action")}
              </Button>
            </div>
          )}
        </CardBody>
      </Card>

      <Card>
        <CardHeader className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
          <div>
            <CardTitle>{t("offline.changes.title")}</CardTitle>
            <CardDescription>
              {lastSync ? t("offline.changes.lastSync", { when: formatRelative(new Date(lastSync)) }) : t("offline.changes.hint")}
            </CardDescription>
          </div>
          <Button onClick={syncNow} loading={syncing} disabled={!reachable || pending.length === 0}>
            <RefreshCw className="size-4" aria-hidden />
            {t("offline.sync.action")}
          </Button>
        </CardHeader>
        <CardBody className="pt-0">
          {entries.length === 0 ? (
            <EmptyState icon={CloudOff} title={t("offline.changes.empty")} description={t("offline.changes.emptyHint")} />
          ) : (
            <ul className="divide-y divide-border">
              {entries.map((e) => (
                <li key={e.id} className="flex flex-col gap-2 py-3 sm:flex-row sm:items-center sm:justify-between">
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-[13.5px] font-medium">{e.label}</span>
                      <Badge tone={STATUS[e.status].tone}>{t(STATUS[e.status].key)}</Badge>
                    </div>
                    <div className="text-[12.5px] text-ink-subtle">
                      {formatRelative(new Date(e.createdAt))}
                      {e.error && <span className="text-danger"> · {e.error}</span>}
                    </div>
                  </div>
                  <div className="flex shrink-0 gap-2">
                    {e.status === "conflict" && (
                      <Button size="sm" variant="primary" onClick={() => setResolving(e)}>
                        <GitMerge className="size-4" aria-hidden />
                        {t("offline.conflict.resolve")}
                      </Button>
                    )}
                    {e.status === "failed" && (
                      <Button size="sm" variant="secondary" onClick={() => void engine?.retry(e.id)}>
                        <RotateCcw className="size-4" aria-hidden />
                        {t("offline.retry")}
                      </Button>
                    )}
                    <Button size="sm" variant="ghost" aria-label={t("offline.discard")} onClick={() => setDiscarding(e)}>
                      <Trash2 className="size-4" aria-hidden />
                    </Button>
                  </div>
                </li>
              ))}
            </ul>
          )}
        </CardBody>
      </Card>

      <ConflictDialog entry={resolving} onClose={() => setResolving(null)} />
      <ConfirmDialog
        open={!!discarding}
        onClose={() => setDiscarding(null)}
        onConfirm={async () => {
          if (discarding) await engine?.discard(discarding.id);
          setDiscarding(null);
        }}
        title={t("offline.discard.title")}
        description={t("offline.discard.hint", { what: discarding?.label ?? "" })}
        confirmLabel={t("offline.discard")}
      />
      <ConfirmDialog
        open={turningOff}
        onClose={() => setTurningOff(false)}
        onConfirm={async () => {
          await setEnabled(false);
          setTurningOff(false);
        }}
        title={t("offline.off.title")}
        description={t(pending.length ? "offline.off.hintPending" : "offline.off.hint", { n: pending.length })}
        confirmLabel={t("offline.off.confirm")}
      />
    </div>
  );
}
