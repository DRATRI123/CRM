"use client";

import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { CalendarClock, CloudUpload, Mail, MessageSquareText, Pencil, PhoneCall, Sparkles, Trash2, Users2, type LucideIcon } from "lucide-react";

import { MemberAvatar } from "@/components/org/member-avatar";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog } from "@/components/ui/dialog";
import { Alert } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { SkeletonRows } from "@/components/ui/page";
import { Tabs } from "@/components/ui/tabs";
import type { Activity, ActivityKind } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { ENTRY_KINDS, eventMessage, toLocalInput, type EntryKind } from "@/lib/crm";
import { toFormErrors } from "@/lib/form";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { useOffline } from "@/lib/offline/context";
import { isQueued } from "@/lib/offline/engine";
import { timelinePath } from "@/lib/offline/paths";
import { useResource } from "@/lib/use-resource";

const ICONS: Record<ActivityKind, LucideIcon> = {
  note: MessageSquareText,
  call: PhoneCall,
  meeting: Users2,
  email: Mail,
  system: Sparkles,
};

/**
 * A lead's or customer's history with a composer on top. `canLog` hides the
 * composer for records that no longer take entries (converted leads).
 */
export function Timeline({
  leadId,
  customerId,
  opportunityId,
  canLog,
  nameOf,
  onChanged,
  version = 0,
}: {
  leadId?: string;
  customerId?: string;
  opportunityId?: string;
  canLog: boolean;
  nameOf: (userId: unknown) => string;
  onChanged?: () => void;
  /** Bump to reload (after something elsewhere on the page logged an event). */
  version?: number;
}) {
  const { t, formatDateTime, formatRelative } = useI18n();
  const { entries } = useOffline();
  const waiting = entries.filter(
    (e) =>
      e.method === "POST" &&
      e.path === "/api/v1/crm/activities" &&
      ((leadId && e.body?.lead_id === leadId) ||
        (customerId && e.body?.customer_id === customerId) ||
        (opportunityId && e.body?.opportunity_id === opportunityId)),
  );
  const { api, active } = useCompany();
  const [filter, setFilter] = useState<"all" | ActivityKind>("all");
  const fetcher = useCallback(
    () => api<Activity[]>(timelinePath({ leadId, customerId, opportunityId, kind: filter === "all" ? undefined : filter })),
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `version` only forces a reload
    [api, leadId, customerId, opportunityId, filter, version],
  );
  const { data, loading, error, reload, setData } = useResource(active ? fetcher : null);
  // Notes written offline appear in the timeline once they have been sent.
  const waitingCount = waiting.length;
  const lastWaiting = useRef(waitingCount);
  useEffect(() => {
    if (waitingCount < lastWaiting.current) void reload();
    lastWaiting.current = waitingCount;
  }, [waitingCount, reload]);
  const [more, setMore] = useState(false);
  const [exhausted, setExhausted] = useState(false);

  const [kind, setKind] = useState<EntryKind>("note");
  const [body, setBody] = useState("");
  const [when, setWhen] = useState("");
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState<string>();
  const [editing, setEditing] = useState<{ id: string; body: string; version: number } | null>(null);
  const [deleting, setDeleting] = useState<Activity | null>(null);
  const [delErr, setDelErr] = useState<string>();

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!body.trim()) return;
    setBusy(true);
    setFormError(undefined);
    try {
      await api("/api/v1/crm/activities", {
        method: "POST",
        body: { lead_id: leadId, customer_id: customerId, opportunity_id: opportunityId, kind, body, occurred_at: when ? new Date(when).toISOString() : undefined },
        offline: { label: t("offline.label.activity", { kind: t(`crm.kind.${kind}`), text: body.trim().slice(0, 60) }) },
      });
      setBody("");
      setWhen("");
      setExhausted(false);
      await reload();
      onChanged?.();
    } catch (err) {
      if (isQueued(err)) {
        setBody("");
        setWhen("");
        return;
      }
      setFormError(toFormErrors(err).form ?? Object.values(toFormErrors(err).fields)[0]);
    } finally {
      setBusy(false);
    }
  };

  const saveEdit = async () => {
    if (!editing) return;
    setBusy(true);
    try {
      const updated = await api<Activity>(`/api/v1/crm/activities/${editing.id}`, { method: "PATCH", body: { version: editing.version, body: editing.body } });
      setData((prev) => prev?.map((a) => (a.id === updated.id ? updated : a)));
      setEditing(null);
    } catch (err) {
      setFormError(toFormErrors(err).form);
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (!deleting) return;
    setBusy(true);
    setDelErr(undefined);
    try {
      await api(`/api/v1/crm/activities/${deleting.id}`, { method: "DELETE" });
      setData((prev) => prev?.filter((a) => a.id !== deleting.id));
      setDeleting(null);
      onChanged?.();
    } catch (err) {
      setDelErr(toFormErrors(err).form);
    } finally {
      setBusy(false);
    }
  };

  const loadMore = async () => {
    const last = data?.[data.length - 1];
    if (!last) return;
    setMore(true);
    try {
      const older = await api<Activity[]>(
        timelinePath({ leadId, customerId, opportunityId, kind: filter === "all" ? undefined : filter, before: last.occurred_at }),
      );
      if (older.length < 50) setExhausted(true);
      setData((prev) => [...(prev ?? []), ...older.filter((o) => !prev?.some((p) => p.id === o.id))]);
    } finally {
      setMore(false);
    }
  };

  const statusLabel = (s: string) => (s ? t(`crm.status.${s}` as MessageKey) : "");
  const describe = (a: Activity) => {
    const m = eventMessage(a, nameOf, statusLabel);
    return t(m.key, m.vars);
  };

  return (
    <Card className="overflow-hidden">
      {canLog && (
        <form onSubmit={submit} className="border-b border-border bg-surface-sunken/40 p-4">
          <Tabs<EntryKind> value={kind} onChange={setKind} label={t("crm.timeline.kind")} items={ENTRY_KINDS.map((k) => ({ key: k, label: t(`crm.kind.${k}`) }))} />
          <textarea
            value={body}
            onChange={(e) => setBody(e.target.value)}
            rows={3}
            maxLength={10000}
            aria-label={t("crm.timeline.body")}
            placeholder={t(`crm.timeline.placeholder.${kind}`)}
            className="mt-3 w-full resize-y rounded-md border border-border bg-surface-raised px-3 py-2 text-[13.5px] leading-6 outline-none placeholder:text-ink-subtle focus:border-accent focus:ring-2 focus:ring-accent/20"
          />
          <div className="mt-2 flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
            <label className="flex items-center gap-2 text-[12.5px] text-ink-muted">
              <CalendarClock className="size-4" aria-hidden />
              <span className="sr-only sm:not-sr-only">{t("crm.timeline.when")}</span>
              <Input type="datetime-local" value={when} max={toLocalInput(new Date(Date.now() + 86400000))} onChange={(e) => setWhen(e.target.value)} className="h-8 w-auto text-[12.5px]" />
            </label>
            <Button type="submit" variant="primary" loading={busy && !editing} disabled={!body.trim()}>
              {t("crm.timeline.log")}
            </Button>
          </div>
          {formError && (
            <div className="mt-2">
              <Alert tone="danger">{formError}</Alert>
            </div>
          )}
        </form>
      )}
      <div className="flex items-center justify-between gap-3 border-b border-border px-4 py-2.5">
        <h2 className="text-[13px] font-semibold">{t("crm.timeline.title")}</h2>
        <select
          value={filter}
          onChange={(e) => {
            setExhausted(false);
            setFilter(e.target.value as "all" | ActivityKind);
          }}
          aria-label={t("crm.timeline.filter")}
          className="h-7 rounded-md border border-border bg-surface-raised px-2 text-[12.5px]"
        >
          <option value="all">{t("crm.timeline.all")}</option>
          {[...ENTRY_KINDS, "system" as const].map((k) => (
            <option key={k} value={k}>
              {t(`crm.kind.${k}`)}
            </option>
          ))}
        </select>
      </div>
      {waiting.length > 0 && (
        <ul className="flex flex-col gap-2 border-b border-border px-4 py-3" aria-label={t("offline.waiting")}>
          {waiting.map((e) => (
            <li key={e.id} className="flex items-start gap-2 text-[13px] text-ink-muted">
              <CloudUpload className="mt-0.5 size-4 shrink-0 text-ink-subtle" aria-hidden />
              <span className="min-w-0 flex-1 break-words">{String(e.body?.body ?? "")}</span>
              <Badge tone={e.status === "pending" ? "neutral" : "danger"}>
                {e.status === "pending" ? t("offline.status.pending") : t("offline.status.failed")}
              </Badge>
            </li>
          ))}
        </ul>
      )}
      {error ? (
        <div className="p-4">
          <Alert tone="danger">{toFormErrors(error).form}</Alert>
        </div>
      ) : loading && !data ? (
        <SkeletonRows rows={3} />
      ) : !data?.length ? (
        <p className="px-4 py-10 text-center text-[13px] text-ink-subtle">{t("crm.timeline.empty")}</p>
      ) : (
        <ol className="relative px-4 py-3">
          {data.map((a) => {
            const Icon = ICONS[a.kind];
            const system = a.kind === "system";
            return (
              <li key={a.id} className="group relative flex gap-3 pb-4 last:pb-1">
                <span className="absolute top-8 bottom-0 left-[15px] w-px bg-border group-last:hidden" aria-hidden />
                <span
                  className={cn(
                    "relative z-10 grid size-8 shrink-0 place-items-center rounded-full border",
                    system ? "border-border bg-surface-sunken text-ink-subtle" : "border-accent/30 bg-accent-soft text-accent",
                  )}
                >
                  <Icon className="size-4" aria-hidden />
                </span>
                <div className="min-w-0 flex-1 pt-1">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[12.5px]">
                    {!system && a.author_name && (
                      <span className="flex items-center gap-1.5 font-medium text-ink">
                        <MemberAvatar name={a.author_name} seed={a.author_user_id ?? a.author_name} size="sm" />
                        {a.author_name}
                      </span>
                    )}
                    {!system && <span className="text-ink-subtle">{t(`crm.kind.${a.kind}`)}</span>}
                    {system && <span className="text-ink">{describe(a)}</span>}
                    <time dateTime={a.occurred_at} title={formatDateTime(new Date(a.occurred_at))} className="text-ink-subtle">
                      · {formatRelative(new Date(a.occurred_at))}
                    </time>
                    {a.edited && <span className="text-ink-subtle">· {t("crm.timeline.edited")}</span>}
                    {system && a.author_name && <span className="text-ink-subtle">· {a.author_name}</span>}
                    {(a.can_edit || a.can_delete) && editing?.id !== a.id && (
                      <span className="ml-auto flex opacity-100 sm:opacity-0 sm:group-focus-within:opacity-100 sm:group-hover:opacity-100">
                        {a.can_edit && (
                          <Button variant="ghost" size="icon" className="size-7" onClick={() => setEditing({ id: a.id, body: a.body, version: a.version })} aria-label={t("crm.timeline.editEntry")}>
                            <Pencil className="size-3.5" />
                          </Button>
                        )}
                        {a.can_delete && (
                          <Button variant="ghost" size="icon" className="size-7" onClick={() => setDeleting(a)} aria-label={t("crm.timeline.deleteEntry")}>
                            <Trash2 className="size-3.5" />
                          </Button>
                        )}
                      </span>
                    )}
                  </div>
                  {system && a.event === "message_sent" && a.body && (
                    <p className="mt-1 rounded-md bg-surface-sunken px-3 py-2 text-[13px] leading-6 break-words whitespace-pre-wrap text-ink-muted">{a.body}</p>
                  )}
                  {!system &&
                    (editing?.id === a.id ? (
                      <div className="mt-2">
                        <textarea
                          value={editing.body}
                          onChange={(e) => setEditing({ ...editing, body: e.target.value })}
                          rows={3}
                          aria-label={t("crm.timeline.body")}
                          className="w-full rounded-md border border-border bg-surface-raised px-3 py-2 text-[13.5px] leading-6 outline-none focus:border-accent"
                        />
                        <div className="mt-1.5 flex justify-end gap-2">
                          <Button variant="ghost" size="sm" onClick={() => setEditing(null)}>
                            {t("common.cancel")}
                          </Button>
                          <Button variant="primary" size="sm" loading={busy} disabled={!editing.body.trim()} onClick={() => void saveEdit()}>
                            {t("common.save")}
                          </Button>
                        </div>
                      </div>
                    ) : (
                      <p className="mt-1 text-[13.5px] leading-6 break-words whitespace-pre-wrap text-ink">{a.body}</p>
                    ))}
                </div>
              </li>
            );
          })}
        </ol>
      )}
      {data && data.length >= 50 && !exhausted && (
        <div className="border-t border-border p-2 text-center">
          <Button variant="ghost" size="sm" loading={more} onClick={() => void loadMore()}>
            {t("crm.timeline.older")}
          </Button>
        </div>
      )}
      <ConfirmDialog
        open={!!deleting}
        onClose={() => setDeleting(null)}
        onConfirm={() => void remove()}
        title={t("crm.timeline.deleteTitle")}
        description={t("crm.timeline.deleteBody")}
        confirmLabel={t("common.delete")}
        busy={busy}
        error={delErr}
      />
    </Card>
  );
}
