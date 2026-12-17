"use client";

import { ArrowDown, ArrowUp, Plus, Trash2 } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { Line, LineInput } from "@/lib/api";
import { cn } from "@/lib/cn";
import { formatMoney } from "@/lib/hr";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { centsToString, documentTotals, emptyLine, lineMath } from "@/lib/sales";

const MAX_LINES = 200;

/** Editable priced lines with a live, exact preview of every amount. */
export function LineEditor({
  lines,
  onChange,
  currency,
  errors,
}: {
  lines: LineInput[];
  onChange: (lines: LineInput[]) => void;
  currency: string;
  errors: Record<string, string>;
}) {
  const { t, locale } = useI18n();
  const set = (i: number, patch: Partial<LineInput>) => onChange(lines.map((l, j) => (j === i ? { ...l, ...patch } : l)));
  const move = (i: number, d: -1 | 1) => {
    const next = [...lines];
    const [x] = next.splice(i, 1);
    if (x) next.splice(i + d, 0, x);
    onChange(next);
  };
  const err = (i: number, f: string) => errors[`lines[${i}].${f}`];
  const money = (v: string) => formatMoney(locale, v, currency);

  return (
    <div>
      <div className="hidden grid-cols-[minmax(0,3fr)_88px_72px_112px_72px_72px_112px_64px] gap-2 px-1 pb-2 text-[11.5px] font-medium tracking-wide text-ink-subtle uppercase lg:grid">
        <span>{t("sales.line.description")}</span>
        <span className="text-right">{t("sales.line.qty")}</span>
        <span>{t("sales.line.unit")}</span>
        <span className="text-right">{t("sales.line.price")}</span>
        <span className="text-right">{t("sales.line.discount")}</span>
        <span className="text-right">{t("sales.line.tax")}</span>
        <span className="text-right">{t("sales.line.amount")}</span>
        <span />
      </div>
      <ol className="flex flex-col gap-2">
        {lines.map((l, i) => {
          const m = lineMath(l);
          const label = (k: string) => `${t(k as MessageKey)} — ${t("sales.line.n", { n: String(i + 1) })}`;
          const cell = (f: keyof LineInput, k: string, cls: string, mode: "decimal" | "text" = "decimal") => (
            <label className="flex flex-col gap-1">
              <span className="text-[11.5px] text-ink-subtle lg:sr-only">{t(k as MessageKey)}</span>
              <Input
                aria-label={label(k)}
                inputMode={mode}
                value={l[f] ?? ""}
                invalid={!!err(i, f)}
                title={err(i, f)}
                onChange={(e) => set(i, { [f]: e.target.value })}
                className={cn("h-8 text-[13px]", cls)}
              />
            </label>
          );
          return (
            <li
              key={i}
              className="grid grid-cols-2 gap-2 rounded-md border border-border bg-surface-raised p-3 sm:grid-cols-3 lg:grid-cols-[minmax(0,3fr)_88px_72px_112px_72px_72px_112px_64px] lg:items-center lg:border-0 lg:bg-transparent lg:p-1"
            >
              <div className="col-span-2 sm:col-span-3 lg:col-span-1">
                {cell("description", "sales.line.description", "", "text")}
              </div>
              {cell("quantity", "sales.line.qty", "text-right font-mono tabular-nums")}
              {cell("unit", "sales.line.unit", "", "text")}
              {cell("unit_price", "sales.line.price", "text-right font-mono tabular-nums")}
              {cell("discount_pct", "sales.line.discount", "text-right font-mono tabular-nums")}
              {cell("tax_pct", "sales.line.tax", "text-right font-mono tabular-nums")}
              <div className="flex flex-col justify-end gap-1 text-right">
                <span className="text-[11.5px] text-ink-subtle lg:sr-only">{t("sales.line.amount")}</span>
                <span className="font-mono text-[13px] leading-8 tabular-nums">{m ? money(centsToString(m.net + m.tax)) : "—"}</span>
              </div>
              <div className="col-span-2 flex items-center justify-end gap-0.5 sm:col-span-3 lg:col-span-1">
                <Button variant="ghost" size="icon" className="size-7" disabled={i === 0} onClick={() => move(i, -1)} aria-label={t("sales.line.up", { n: String(i + 1) })}>
                  <ArrowUp className="size-3.5" aria-hidden />
                </Button>
                <Button variant="ghost" size="icon" className="size-7" disabled={i === lines.length - 1} onClick={() => move(i, 1)} aria-label={t("sales.line.down", { n: String(i + 1) })}>
                  <ArrowDown className="size-3.5" aria-hidden />
                </Button>
                <Button variant="ghost" size="icon" className="size-7" onClick={() => onChange(lines.filter((_, j) => j !== i))} aria-label={t("sales.line.remove", { n: String(i + 1) })}>
                  <Trash2 className="size-3.5" aria-hidden />
                </Button>
              </div>
              {Object.keys(errors).some((k) => k.startsWith(`lines[${i}].`)) && (
                <p className="col-span-full text-[12px] text-danger" role="alert">
                  {Object.entries(errors)
                    .filter(([k]) => k.startsWith(`lines[${i}].`))
                    .map(([k, v]) => `${t(`sales.line.${k.split(".").pop()}` as MessageKey)} ${v}`)
                    .join(" · ")}
                </p>
              )}
            </li>
          );
        })}
      </ol>
      <div className="mt-3 flex flex-col gap-4 sm:flex-row sm:items-start sm:justify-between">
        <Button variant="secondary" size="sm" disabled={lines.length >= MAX_LINES} onClick={() => onChange([...lines, emptyLine()])}>
          <Plus className="size-4" aria-hidden />
          {t("sales.line.add")}
        </Button>
        <TotalsBlock currency={currency} totals={documentTotals(lines)} />
      </div>
      {errors.lines && <p className="mt-2 text-[12.5px] text-danger">{t("sales.line.lines")} {errors.lines}</p>}
    </div>
  );
}

export function TotalsBlock({
  currency,
  totals,
}: {
  currency: string;
  totals: { subtotal: string; discount: string; tax: string; total: string; complete?: boolean };
}) {
  const { t, locale } = useI18n();
  const money = (v: string) => formatMoney(locale, v, currency);
  const row = (k: string, v: string, strong = false) => (
    <div className={cn("flex justify-between gap-8", strong && "border-t border-border pt-2 text-[15px] font-semibold")}>
      <dt className={strong ? "" : "text-ink-muted"}>{t(k as MessageKey)}</dt>
      <dd className="font-mono tabular-nums">{v}</dd>
    </div>
  );
  return (
    <dl className="flex min-w-64 flex-col gap-1.5 text-[13.5px]">
      {row("sales.total.subtotal", money(totals.subtotal))}
      {totals.discount !== "0.00" && row("sales.total.discount", `− ${money(totals.discount)}`)}
      {row("sales.total.tax", money(totals.tax))}
      {row("sales.total.total", money(totals.total), true)}
      {totals.complete === false && <p className="text-[12px] text-ink-subtle">{t("sales.total.incomplete")}</p>}
    </dl>
  );
}

/** Saved lines, read-only (also used for printing). */
export function LineTable({ lines, currency }: { lines: Line[]; currency: string }) {
  const { t, locale } = useI18n();
  const money = (v: string) => formatMoney(locale, v, currency);
  const num = (v: string) => (v.includes(".") ? v.replace(/\.?0+$/, "") : v);
  return (
    <div className="overflow-x-auto">
      <table className="w-full min-w-[560px] text-[13px]">
        <thead>
          <tr className="border-b border-border text-left text-[11.5px] tracking-wide text-ink-subtle uppercase">
            <th className="w-8 py-2 pr-2 font-medium">#</th>
            <th className="py-2 pr-3 font-medium">{t("sales.line.description")}</th>
            <th className="py-2 pr-3 text-right font-medium">{t("sales.line.qty")}</th>
            <th className="py-2 pr-3 text-right font-medium">{t("sales.line.price")}</th>
            <th className="py-2 pr-3 text-right font-medium">{t("sales.line.discount")}</th>
            <th className="py-2 pr-3 text-right font-medium">{t("sales.line.tax")}</th>
            <th className="py-2 text-right font-medium">{t("sales.line.amount")}</th>
          </tr>
        </thead>
        <tbody>
          {lines.map((l, i) => (
            <tr key={l.id} className="border-b border-border/70 align-top">
              <td className="py-2.5 pr-2 text-ink-subtle tabular-nums">{i + 1}</td>
              <td className="py-2.5 pr-3">{l.description}</td>
              <td className="py-2.5 pr-3 text-right font-mono whitespace-nowrap tabular-nums">
                {num(l.quantity)} {l.unit}
              </td>
              <td className="py-2.5 pr-3 text-right font-mono tabular-nums">{money(l.unit_price)}</td>
              <td className="py-2.5 pr-3 text-right font-mono tabular-nums">{num(l.discount_pct) === "0" ? "—" : `${num(l.discount_pct)}%`}</td>
              <td className="py-2.5 pr-3 text-right font-mono tabular-nums">{num(l.tax_pct) === "0" ? "—" : `${num(l.tax_pct)}%`}</td>
              <td className="py-2.5 text-right font-mono tabular-nums">{money(l.amount)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
