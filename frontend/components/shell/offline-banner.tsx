"use client";

import Link from "next/link";
import { CloudOff, RefreshCw, TriangleAlert } from "lucide-react";

import { useI18n } from "@/lib/i18n";
import { useOffline } from "@/lib/offline/context";

/** One line under the top bar: offline, changes waiting, or changes that need a decision. */
export function OfflineBanner() {
  const { t } = useI18n();
  const { enabled, reachable, pending, needsAttention, syncing } = useOffline();
  const link = (
    <Link href="/account/offline" className="font-medium underline underline-offset-2">
      {t("offline.title")}
    </Link>
  );
  if (!reachable)
    return (
      <div role="status" className="flex items-start gap-2 border-b border-warning/30 bg-warning-soft px-4 py-2 text-[13px] text-warning md:px-8">
        <CloudOff className="mt-0.5 size-4 shrink-0" aria-hidden />
        <p>
          {t("offline.banner.offline")}{" "}
          {enabled
            ? pending.length
              ? t("offline.banner.waiting", { n: pending.length })
              : t("offline.banner.saved")
            : t("offline.banner.off")}{" "}
          {link}
        </p>
      </div>
    );
  if (needsAttention.length)
    return (
      <div role="status" className="flex items-start gap-2 border-b border-danger/30 bg-danger-soft px-4 py-2 text-[13px] text-danger md:px-8">
        <TriangleAlert className="mt-0.5 size-4 shrink-0" aria-hidden />
        <p>
          {t("offline.banner.attention", { n: needsAttention.length })} {link}
        </p>
      </div>
    );
  if (pending.length)
    return (
      <div role="status" className="flex items-center gap-2 border-b border-border bg-surface-sunken px-4 py-2 text-[13px] text-ink-muted md:px-8">
        <RefreshCw className={syncing ? "size-4 animate-spin" : "size-4"} aria-hidden />
        <p>
          {t("offline.banner.sending", { n: pending.length })} {link}
        </p>
      </div>
    );
  return null;
}
