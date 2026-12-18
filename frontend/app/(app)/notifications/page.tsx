"use client";

import { Suspense, useCallback, useEffect, useState } from "react";
import { useRouter, useSearchParams } from "next/navigation";
import { BellOff, CheckCheck, Loader2, X } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Tabs } from "@/components/ui/tabs";
import { ApiError, type Inbox, type NotificationItem, type NotificationPreference } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { KindIcon, safeLink } from "@/lib/notifications";

type View = "all" | "unread" | "settings";

export default function NotificationsPage() {
  return (
    <Suspense fallback={null}>
      <Notifications />
    </Suspense>
  );
}

function Notifications() {
  const { t } = useI18n();
  const params = useSearchParams();
  const router = useRouter();
  const view: View = params.get("settings") ? "settings" : params.get("unread") ? "unread" : "all";
  const go = (v: View) => router.replace(v === "all" ? "/notifications" : v === "unread" ? "/notifications?unread=1" : "/notifications?settings=1");
  return (
    <>
      <PageHeader title={t("nt.title")} description={t("nt.subtitle")} />
      <Tabs
        value={view}
        onChange={go}
        label={t("nt.title")}
        className="mb-5"
        items={[
          { key: "all", label: t("nt.all") },
          { key: "unread", label: t("nt.unreadTab") },
          { key: "settings", label: t("nt.settings") },
        ]}
      />
      {view === "settings" ? <Preferences /> : <List unreadOnly={view === "unread"} key={view} />}
    </>
  );
}

function List({ unreadOnly }: { unreadOnly: boolean }) {
  const { t, formatRelative } = useI18n();
  const { api } = useCompany();
  const router = useRouter();
  const [items, setItems] = useState<NotificationItem[] | null>(null);
  const [next, setNext] = useState<string | null>(null);
  const [unread, setUnread] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [more, setMore] = useState(false);

  const load = useCallback(
    async (before?: string) => {
      const q = new URLSearchParams({ limit: "30" });
      if (unreadOnly) q.set("unread", "true");
      if (before) q.set("before", before);
      try {
        const r = await api<Inbox>(`/api/v1/notifications?${q}`);
        setItems((prev) => (before && prev ? [...prev, ...r.items] : r.items));
        setNext(r.next);
        setUnread(r.unread);
        setError(null);
      } catch (e) {
        setError(e instanceof ApiError ? e.message : t("nt.loadFailed"));
      }
    },
    [api, unreadOnly, t],
  );
  useEffect(() => {
    void load();
  }, [load]);

  const open = async (n: NotificationItem) => {
    if (!n.read_at) {
      const r = await api<{ unread: number }>(`/api/v1/notifications/${n.id}/read`, { method: "POST" }).catch(() => null);
      if (r) setUnread(r.unread);
    }
    const href = safeLink(n.link);
    if (href) router.push(href);
  };
  const dismiss = async (n: NotificationItem) => {
    await api(`/api/v1/notifications/${n.id}`, { method: "DELETE" }).catch(() => undefined);
    setItems((prev) => prev?.filter((i) => i.id !== n.id) ?? prev);
    if (!n.read_at) setUnread((u) => Math.max(0, u - 1));
  };
  const readAll = async () => {
    await api("/api/v1/notifications/read-all", { method: "POST" });
    setUnread(0);
    setItems((prev) => (unreadOnly ? [] : (prev?.map((i) => ({ ...i, read_at: i.read_at ?? new Date().toISOString() })) ?? prev)));
  };

  if (error) return <Alert tone="danger">{error}</Alert>;
  return (
    <Card className="overflow-hidden">
      <div className="flex items-center justify-between border-b border-border px-5 py-3">
        <p className="text-[13px] text-ink-muted">{t("nt.unreadCount", { n: unread })}</p>
        <Button variant="ghost" size="sm" onClick={() => void readAll()} disabled={unread === 0}>
          <CheckCheck className="size-4" />
          {t("nt.readAll")}
        </Button>
      </div>
      {items === null ? (
        <SkeletonRows rows={5} />
      ) : items.length === 0 ? (
        <EmptyState icon={BellOff} title={t(unreadOnly ? "nt.noUnread" : "nt.empty")} description={t("nt.emptyHint")} />
      ) : (
        <ul className="divide-y divide-border">
          {items.map((n) => (
            <li key={n.id} className={cn("group flex items-start gap-3 px-5 py-3.5", !n.read_at && "bg-accent-soft/30")}>
              <KindIcon kind={n.kind} />
              <button type="button" onClick={() => void open(n)} className="min-w-0 flex-1 text-left">
                <span className={cn("block text-[14px] leading-snug", !n.read_at ? "font-semibold" : "text-ink-muted")}>{n.title}</span>
                {n.body && <span className="mt-0.5 block text-[13px] text-ink-muted">{n.body}</span>}
                <span className="mt-1 block text-[12px] text-ink-subtle">
                  {[t(`nt.kind.${n.kind}` as MessageKey), n.actor_name, formatRelative(new Date(n.created_at))].filter(Boolean).join(" · ")}
                </span>
              </button>
              <button
                type="button"
                onClick={() => void dismiss(n)}
                aria-label={t("nt.dismiss")}
                className="grid size-8 shrink-0 place-items-center rounded-md text-ink-subtle hover:bg-surface-sunken hover:text-ink sm:opacity-0 sm:group-hover:opacity-100 sm:focus:opacity-100"
              >
                <X className="size-4" />
              </button>
            </li>
          ))}
        </ul>
      )}
      {next && (
        <div className="border-t border-border p-3 text-center">
          <Button
            variant="ghost"
            size="sm"
            disabled={more}
            onClick={async () => {
              setMore(true);
              await load(next);
              setMore(false);
            }}
          >
            {more && <Loader2 className="size-4 animate-spin" />}
            {t("nt.older")}
          </Button>
        </div>
      )}
    </Card>
  );
}

function Preferences() {
  const { t } = useI18n();
  const { api, active } = useCompany();
  const [prefs, setPrefs] = useState<NotificationPreference[] | null>(null);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api<NotificationPreference[]>("/api/v1/notifications/preferences")
      .then(setPrefs)
      .catch(() => setError(t("nt.loadFailed")));
  }, [api, t]);

  const change = async (kind: string, patch: Partial<NotificationPreference>) => {
    if (!prefs) return;
    const nextPrefs = prefs.map((p) => (p.kind === kind ? { ...p, ...patch } : p));
    setPrefs(nextPrefs);
    setSaved(false);
    try {
      const r = await api<NotificationPreference[]>("/api/v1/notifications/preferences", {
        method: "PUT",
        body: nextPrefs.filter((p) => p.kind === kind),
      });
      setPrefs(r);
      setSaved(true);
      setError(null);
    } catch {
      setError(t("nt.saveFailed"));
    }
  };

  if (error && !prefs) return <Alert tone="danger">{error}</Alert>;
  if (!prefs) return <SkeletonRows rows={4} />;
  return (
    <Card className="overflow-hidden">
      <div className="border-b border-border px-5 py-3.5">
        <p className="text-[13.5px] text-ink-muted">{t("nt.settingsHint", { company: active?.company_name ?? "" })}</p>
      </div>
      <table className="w-full text-[13.5px]">
        <thead>
          <tr className="border-b border-border text-left text-[12px] text-ink-subtle">
            <th className="px-5 py-2.5 font-medium">{t("nt.event")}</th>
            <th className="w-20 px-3 py-2.5 text-center font-medium">{t("nt.inApp")}</th>
            <th className="w-20 px-3 py-2.5 text-center font-medium">{t("nt.email")}</th>
          </tr>
        </thead>
        <tbody className="divide-y divide-border">
          {prefs.map((p) => (
            <tr key={p.kind}>
              <td className="px-5 py-3">
                <div className="flex items-center gap-3">
                  <KindIcon kind={p.kind} />
                  <div>
                    <p className="font-medium">{t(`nt.kind.${p.kind}` as MessageKey)}</p>
                    <p className="text-[12.5px] text-ink-muted">{t(`nt.kindHint.${p.kind}` as MessageKey)}</p>
                  </div>
                </div>
              </td>
              <td className="px-3 py-3 text-center">
                <input
                  type="checkbox"
                  className="size-4 accent-[var(--accent)]"
                  checked={p.in_app}
                  aria-label={`${t(`nt.kind.${p.kind}` as MessageKey)} — ${t("nt.inApp")}`}
                  onChange={(e) => void change(p.kind, { in_app: e.target.checked })}
                />
              </td>
              <td className="px-3 py-3 text-center">
                {p.email_available ? (
                  <input
                    type="checkbox"
                    className="size-4 accent-[var(--accent)]"
                    checked={p.email}
                    aria-label={`${t(`nt.kind.${p.kind}` as MessageKey)} — ${t("nt.email")}`}
                    onChange={(e) => void change(p.kind, { email: e.target.checked })}
                  />
                ) : (
                  <span className="text-[12px] text-ink-subtle" title={t("nt.emailAlways")}>
                    {t("nt.always")}
                  </span>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <div className="border-t border-border px-5 py-2.5 text-[12.5px]" aria-live="polite">
        {error ? <span className="text-danger">{error}</span> : saved ? <span className="text-success">{t("nt.saved")}</span> : <span className="text-ink-subtle">{t("nt.autoSave")}</span>}
      </div>
    </Card>
  );
}
