"use client";

import { useEffect, useRef, useState } from "react";
import Link from "next/link";
import { Check, ChevronsUpDown, Plus } from "lucide-react";

import { cn } from "@/lib/cn";
import { monogram, useCompany } from "@/lib/company";
import { useI18n } from "@/lib/i18n";

export function CompanyMark({ name, color, size = "md" }: { name: string; color: string | null; size?: "sm" | "md" | "lg" }) {
  return (
    <span
      className={cn(
        "grid shrink-0 place-items-center rounded-md font-semibold text-white shadow-[inset_0_-1px_0_rgb(0_0_0/0.15)]",
        size === "sm" && "size-6 text-[10px]",
        size === "md" && "size-7 text-[11px]",
        size === "lg" && "size-10 rounded-lg text-[14px]",
      )}
      style={{ background: color ?? "var(--accent)" }}
      aria-hidden
    >
      {monogram(name)}
    </span>
  );
}

/** Active-company picker at the top of the sidebar. */
export function CompanySwitcher({ compact, onNavigate }: { compact: boolean; onNavigate?: () => void }) {
  const { t } = useI18n();
  const { companies, active, switchTo } = useCompany();
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && setOpen(false);
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  if (!active) {
    return (
      <Link
        href="/onboarding"
        onClick={onNavigate}
        className={cn(
          "flex h-11 items-center gap-2.5 rounded-lg border border-dashed border-border-strong px-2.5 text-[13px] text-ink-muted hover:border-accent hover:text-accent",
          compact && "justify-center px-0",
        )}
        title={compact ? t("company.create") : undefined}
      >
        <Plus className="size-4" aria-hidden />
        {!compact && t("company.create")}
      </Link>
    );
  }

  const role = active.is_owner ? t("company.role.owner") : (active.job_title ?? t("company.role.member"));
  return (
    <div className="relative" ref={ref}>
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={t("company.switch")}
        title={compact ? active.company_name : undefined}
        className={cn(
          "flex h-11 w-full items-center gap-2.5 rounded-lg border border-border bg-surface px-2 text-left shadow-card transition-colors hover:border-border-strong",
          compact && "justify-center border-transparent bg-transparent px-0 shadow-none",
        )}
      >
        <CompanyMark name={active.company_name} color={active.brand_color} />
        {!compact && (
          <>
            <span className="min-w-0 flex-1 leading-tight">
              <span className="block truncate text-[13px] font-medium">{active.company_name}</span>
              <span className="block truncate text-[11px] text-ink-subtle">{role}</span>
            </span>
            <ChevronsUpDown className="size-3.5 shrink-0 text-ink-subtle" aria-hidden />
          </>
        )}
      </button>
      {open && (
        <div className="animate-pop-in absolute top-full left-0 z-50 mt-1.5 w-[260px] rounded-lg border border-border bg-surface-raised p-1.5 shadow-pop">
          <div className="px-2 pt-1 pb-1.5 text-[11px] font-medium tracking-wider text-ink-subtle uppercase">{t("company.yourCompanies")}</div>
          <ul role="listbox" aria-label={t("company.switch")} className="max-h-72 overflow-y-auto">
            {companies.map((c) => {
              const selected = c.company_id === active.company_id;
              return (
                <li key={c.company_id}>
                  <button
                    type="button"
                    role="option"
                    aria-selected={selected}
                    onClick={() => {
                      switchTo(c.company_id);
                      setOpen(false);
                      onNavigate?.();
                    }}
                    className="flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-left hover:bg-surface-sunken"
                  >
                    <CompanyMark name={c.company_name} color={c.brand_color} size="sm" />
                    <span className="min-w-0 flex-1 truncate text-[13px]">{c.company_name}</span>
                    {selected && <Check className="size-4 text-accent" aria-hidden />}
                  </button>
                </li>
              );
            })}
          </ul>
          <div className="my-1 h-px bg-border" />
          <Link
            href="/onboarding"
            onClick={() => {
              setOpen(false);
              onNavigate?.();
            }}
            className="flex items-center gap-2.5 rounded-md px-2 py-2 text-[13px] text-ink-muted hover:bg-surface-sunken hover:text-ink"
          >
            <span className="grid size-6 place-items-center rounded-md border border-dashed border-border-strong">
              <Plus className="size-3.5" aria-hidden />
            </span>
            {t("company.create")}
          </Link>
        </div>
      )}
    </div>
  );
}
