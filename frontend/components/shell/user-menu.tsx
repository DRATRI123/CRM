"use client";

import { useEffect, useRef, useState } from "react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { CloudOff, LogOut, ShieldCheck, UserRound } from "lucide-react";

import { cn } from "@/lib/cn";
import { useAuth } from "@/lib/auth";
import { ConfirmDialog } from "@/components/ui/dialog";
import { useI18n } from "@/lib/i18n";
import { useOffline } from "@/lib/offline/context";

export function UserMenu() {
  const { t } = useI18n();
  const { me, logout } = useAuth();
  const router = useRouter();
  const [open, setOpen] = useState(false);
  const { entries } = useOffline();
  const [confirming, setConfirming] = useState(false);
  const signOut = async () => {
    setConfirming(false);
    await logout();
    router.replace("/login");
  };
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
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
  }, [open]);

  if (!me) return null;
  const name = me.user.display_name || me.user.full_name;
  const initials = me.user.full_name.split(/\s+/).map((p) => p[0]).slice(0, 2).join("").toUpperCase();

  const item = "flex w-full items-center gap-2.5 rounded-md px-2.5 py-2 text-left text-[13.5px] text-ink-muted hover:bg-surface-sunken hover:text-ink";

  return (
    <div className="relative ml-1" ref={ref}>
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={t("user.menu")}
        className="grid size-8 place-items-center rounded-full bg-ink text-[12px] font-semibold text-canvas ring-offset-2 ring-offset-canvas transition hover:ring-2 hover:ring-border-strong"
      >
        {initials}
      </button>
      {open && (
        <div role="menu" className="animate-pop-in absolute right-0 z-40 mt-2 w-60 rounded-lg border border-border bg-surface-raised p-1.5 shadow-pop">
          <div className="px-2.5 pt-1.5 pb-2.5">
            <div className="truncate text-[13.5px] font-medium">{name}</div>
            <div className="truncate text-[12px] text-ink-subtle">{me.user.email}</div>
          </div>
          <div className="my-1 h-px bg-border" />
          <Link role="menuitem" href="/account" className={item} onClick={() => setOpen(false)}>
            <UserRound className="size-4" aria-hidden />
            {t("nav.profile")}
          </Link>
          <Link role="menuitem" href="/account/security" className={item} onClick={() => setOpen(false)}>
            <ShieldCheck className="size-4" aria-hidden />
            {t("nav.security")}
          </Link>
          <Link role="menuitem" href="/account/offline" className={item} onClick={() => setOpen(false)}>
            <CloudOff className="size-4" aria-hidden />
            {t("offline.title")}
          </Link>
          <div className="my-1 h-px bg-border" />
          <button
            role="menuitem"
            type="button"
            className={cn(item, "hover:text-danger")}
            onClick={async () => {
              setOpen(false);
              // Signing out removes this person's data from the device, unsent changes included.
              if (entries.length) setConfirming(true);
              else await signOut();
            }}
          >
            <LogOut className="size-4" aria-hidden />
            {t("user.signOut")}
          </button>
        </div>
      )}
      <ConfirmDialog
        open={confirming}
        onClose={() => setConfirming(false)}
        onConfirm={signOut}
        title={t("offline.signOut.title")}
        description={t("offline.signOut.hint", { n: entries.length })}
        confirmLabel={t("user.signOut")}
      />
    </div>
  );
}
