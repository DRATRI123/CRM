"use client";

import Link from "next/link";
import { Check, ExternalLink, Minus } from "lucide-react";

import type { CustomField, RefLabel } from "@/lib/api";
import { cn } from "@/lib/cn";
import { formatMoney } from "@/lib/hr";
import { intlLocale, useI18n } from "@/lib/i18n";

/** A field's value for reading: lists, detail pages and previews. `plain` renders text only (no links), for use inside a link. */
export function FieldValue({ field, value, refs, compact, plain }: { field: CustomField; value: unknown; refs?: Record<string, RefLabel>; compact?: boolean; plain?: boolean }) {
  const { locale, formatDate, formatDateTime } = useI18n();
  if (value === undefined || value === null || value === "" || (Array.isArray(value) && value.length === 0)) {
    return <span className="text-ink-subtle">—</span>;
  }
  const o = field.options;
  const num = (n: number, places: number) => new Intl.NumberFormat(intlLocale[locale], { maximumFractionDigits: places, minimumFractionDigits: 0 }).format(n);
  if (plain && (field.field_type === "email" || field.field_type === "phone" || field.field_type === "url")) {
    return <span className="truncate">{String(value).replace(/^https?:\/\//, "")}</span>;
  }
  if (plain && field.field_type === "relation") return <span>{refs?.[String(value)]?.label ?? "—"}</span>;
  switch (field.field_type) {
    case "number":
    case "formula":
      return <span className="font-mono tabular-nums">{num(Number(value), o.decimals ?? 2)}</span>;
    case "percent":
      return <span className="font-mono tabular-nums">{num(Number(value), o.decimals ?? 2)}%</span>;
    case "currency":
      return <span className="font-mono tabular-nums">{o.currency ? formatMoney(locale, String(value), o.currency) : num(Number(value), 2)}</span>;
    case "date":
      return <span className="whitespace-nowrap">{formatDate(new Date(`${String(value)}T00:00:00`))}</span>;
    case "datetime":
      return <span className="whitespace-nowrap">{formatDateTime(new Date(String(value)))}</span>;
    case "boolean":
      return value ? <Check className="size-4 text-success" aria-label="✓" /> : <Minus className="size-4 text-ink-subtle" aria-label="—" />;
    case "select": {
      const c = o.choices?.find((x) => x.value === value);
      return <ChoiceChip label={c?.label ?? String(value)} color={c?.color} />;
    }
    case "multi_select":
      return (
        <span className="inline-flex flex-wrap gap-1">
          {(value as string[]).map((v) => {
            const c = o.choices?.find((x) => x.value === v);
            return <ChoiceChip key={v} label={c?.label ?? v} color={c?.color} />;
          })}
        </span>
      );
    case "email":
      return (
        <a href={`mailto:${String(value)}`} className="text-accent hover:underline">
          {String(value)}
        </a>
      );
    case "phone":
      return (
        <a href={`tel:${String(value)}`} className="font-mono text-accent hover:underline">
          {String(value)}
        </a>
      );
    case "url":
      return (
        <a href={String(value)} target="_blank" rel="noopener noreferrer nofollow" className="inline-flex max-w-full items-center gap-1 text-accent hover:underline">
          <span className="truncate">{String(value).replace(/^https?:\/\//, "")}</span>
          <ExternalLink className="size-3 shrink-0" aria-hidden />
        </a>
      );
    case "user":
      return <span>{refs?.[String(value)]?.label ?? "—"}</span>;
    case "relation": {
      const r = refs?.[String(value)];
      if (!r) return <span className="text-ink-subtle">—</span>;
      const href = r.kind === "customer" ? `/crm/customer?id=${String(value)}` : `/modules/record?id=${String(value)}`;
      return (
        <Link href={href} className="relative z-[1] text-accent hover:underline">
          {r.label}
          {r.sub && !compact && <span className="ml-1.5 font-mono text-[11.5px] text-ink-subtle">{r.sub}</span>}
        </Link>
      );
    }
    case "textarea":
      return <span className={cn(compact ? "line-clamp-1" : "whitespace-pre-wrap")}>{String(value)}</span>;
    default:
      return <span className={cn(compact && "line-clamp-1")}>{String(value)}</span>;
  }
}

export function ChoiceChip({ label, color }: { label: string; color?: string }) {
  return (
    <span
      className="inline-flex h-5 items-center gap-1.5 rounded-full border border-border bg-surface-raised px-2 text-[12px] whitespace-nowrap"
      style={color ? { borderColor: `${color}55`, backgroundColor: `${color}14` } : undefined}
    >
      {color && <span className="size-1.5 rounded-full" style={{ backgroundColor: color }} aria-hidden />}
      {label}
    </span>
  );
}
