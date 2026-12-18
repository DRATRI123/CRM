"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { Bell, CheckCheck } from "lucide-react";

import type { Inbox, NotificationItem } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { useI18n } from "@/lib/i18n";
import { KindIcon, safeLink } from "@/lib/notifications";

const POLL_MS = 60_000;

/** The bell in the top bar: unread count, the latest few, mark as read. */
export function NotificationBell() {
  const { t, formatRelative } = useI18n();
  const { api, active } = useCompany();
  const router = useRouter();
  const [open, setOpen] = useState(false);
  const [inbox, setInbox] = useState<Inbox | null>(null);
  const [unread, setUnread] = useState(0);
  const ref = useRef<HTMLDivElement>(null);

  const refreshCount = useCallback(async () => {
    if (!active || document.visibilityState !== "visible") return;
    try {
      const r = await api<{ unread: number }>("/api/v1/notifications/unread");
      setUnread(r.unread);
    } catch {
      /* the bell stays as it was; the next poll tries again */
    }
  }, [api, active]);

  const loadInbox = useCallback(async () => {
    try {
      const r = await api<Inbox>("/api/v1/notifications?limit=8");
      setInbox(r);
      setUnread(r.unread);
    } catch {
      setInbox({ items: [], unread, next: null });
    }
  }, [api, unread]);

  useEffect(() => {
    void refreshCount();
    const id = window.setInterval(() => void refreshCount(), POLL_MS);
    const onFocus = () => void refreshCount();
    window.addEventListener("focus", onFocus);
    return () => {
      window.clearInterval(id);
      window.removeEventListener("focus", onFocus);
    };
  }, [refreshCount]);

  useEffect(() => {
    if (!open) return;
    void loadInbox();
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
    // Load once per opening.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  if (!active) return null;

  const openItem = async (n: NotificationItem) => {
    setOpen(false);
    if (!n.read_at) {
      try {
        const r = await api<{ unread: number }>(`/api/v1/notifications/${n.id}/read`, { method: "POST" });
        setUnread(r.unread);
      } catch {
        /* still open the link */
      }
    }
    const href = safeLink(n.link);
    if (href) router.push(href);
  };

  const readAll = async () => {
    await api("/api/v1/notifications/read-all", { method: "POST" });
    setUnread(0);
    setInbox((prev) => (prev ? { ...prev, unread: 0, items: prev.items.map((i) => ({ ...i, read_at: i.read_at ?? new Date().toISOString() })) } : prev));
  };

  const label = unread > 0 ? t("nt.bellUnread", { n: unread > 99 ? "99+" : String(unread) }) : t("nt.bell");

  return (
    <div className="relative" ref={ref}>
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-label={label}
        aria-expanded={open}
        aria-haspopup="dialog"
        className="relative grid size-9 place-items-center rounded-md text-ink-muted hover:bg-surface-sunken hover:text-ink"
      >
        <Bell className="size-4" />
        {unread > 0 && (
          <span className="absolute right-1 top-1 grid min-w-4 place-items-center rounded-full bg-danger px-1 text-[10px] font-semibold leading-4 text-white">
            {unread > 99 ? "99+" : unread}
          </span>
        )}
      </button>
      {open && (
        <div
          role="dialog"
          aria-label={t("nt.title")}
          className="fixed inset-x-2 top-14 z-50 overflow-hidden rounded-xl border border-border bg-surface shadow-lg sm:absolute sm:inset-x-auto sm:right-0 sm:top-11 sm:w-96"
        >
          <div className="flex items-center justify-between border-b border-border px-4 py-2.5">
            <p className="text-[13.5px] font-semibold">{t("nt.title")}</p>
            {unread > 0 && (
              <button type="button" onClick={() => void readAll()} className="flex items-center gap-1 text-[12.5px] text-accent hover:underline">
                <CheckCheck className="size-3.5" />
                {t("nt.readAll")}
              </button>
            )}
          </div>
          <ul className="max-h-[60dvh] overflow-y-auto">
            {inbox === null && <li className="px-4 py-6 text-center text-[13px] text-ink-subtle">{t("common.loading")}</li>}
            {inbox?.items.length === 0 && <li className="px-4 py-8 text-center text-[13px] text-ink-subtle">{t("nt.empty")}</li>}
            {inbox?.items.map((n) => (
              <li key={n.id}>
                <button
                  type="button"
                  onClick={() => void openItem(n)}
                  className={cn("flex w-full gap-3 px-4 py-3 text-left hover:bg-surface-sunken", !n.read_at && "bg-accent-soft/40")}
                >
                  <KindIcon kind={n.kind} />
                  <span className="min-w-0 flex-1">
                    <span className={cn("block text-[13px] leading-snug", !n.read_at ? "font-semibold text-ink" : "text-ink-muted")}>{n.title}</span>
                    {n.body && <span className="mt-0.5 block truncate text-[12px] text-ink-subtle">{n.body}</span>}
                    <span className="mt-0.5 block text-[11.5px] text-ink-subtle">
                      {[n.actor_name, formatRelative(new Date(n.created_at))].filter(Boolean).join(" · ")}
                    </span>
                  </span>
                  {!n.read_at && <span className="mt-1.5 size-2 shrink-0 rounded-full bg-accent" aria-label={t("nt.unread")} />}
                </button>
              </li>
            ))}
          </ul>
          <Link
            href="/notifications"
            onClick={() => setOpen(false)}
            className="block border-t border-border px-4 py-2.5 text-center text-[13px] font-medium text-accent hover:bg-surface-sunken"
          >
            {t("nt.seeAll")}
          </Link>
        </div>
      )}
    </div>
  );
}
