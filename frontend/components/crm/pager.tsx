"use client";

import { ChevronLeft, ChevronRight } from "lucide-react";

import { Button } from "@/components/ui/button";
import { cn } from "@/lib/cn";
import { pageList } from "@/lib/crm";
import { useI18n } from "@/lib/i18n";

export function Pager({ page, perPage, total, onPage }: { page: number; perPage: number; total: number; onPage: (p: number) => void }) {
  const { t } = useI18n();
  const pages = Math.max(1, Math.ceil(total / perPage));
  const from = total === 0 ? 0 : (page - 1) * perPage + 1;
  const to = Math.min(total, page * perPage);
  return (
    <nav className="mt-3 flex flex-col items-center justify-between gap-2 sm:flex-row" aria-label={t("crm.pager.label")}>
      <p className="text-[12.5px] text-ink-subtle tabular-nums">{t("crm.pager.range", { from, to, total })}</p>
      {pages > 1 && (
        <div className="flex items-center gap-1">
          <Button variant="ghost" size="icon" disabled={page <= 1} onClick={() => onPage(page - 1)} aria-label={t("crm.pager.previous")}>
            <ChevronLeft className="size-4" />
          </Button>
          {pageList(page, pages).map((p, i) =>
            p === null ? (
              <span key={`gap${i}`} className="px-1 text-ink-subtle">…</span>
            ) : (
              <button
                key={p}
                type="button"
                onClick={() => onPage(p)}
                aria-current={p === page ? "page" : undefined}
                className={cn(
                  "h-8 min-w-8 rounded-md px-2 font-mono text-[12.5px] tabular-nums transition-colors",
                  p === page ? "bg-accent text-accent-ink" : "text-ink-muted hover:bg-surface-sunken",
                )}
              >
                {p}
              </button>
            ),
          )}
          <Button variant="ghost" size="icon" disabled={page >= pages} onClick={() => onPage(page + 1)} aria-label={t("crm.pager.next")}>
            <ChevronRight className="size-4" />
          </Button>
        </div>
      )}
    </nav>
  );
}
