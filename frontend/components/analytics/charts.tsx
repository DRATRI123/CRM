"use client";

import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ArrowDownRight, ArrowRight, ArrowUpRight } from "lucide-react";

import type { MeasureKind } from "@/lib/api";
import { delta, formatValue, niceTicks } from "@/lib/analytics";
import { cn } from "@/lib/cn";
import { intlLocale, useI18n } from "@/lib/i18n";

/** One bucket ready to draw. */
export type Datum = { id: string; label: string; short: string; value: number | null; drill: { bucket: string | null; none: boolean } | null };

export type ChartProps = {
  data: Datum[];
  kind: MeasureKind;
  currency: string | null;
  onPick?: (d: Datum) => void;
};

function useWidth<T extends HTMLElement>(): [React.RefObject<T | null>, number] {
  const ref = useRef<T>(null);
  const [w, setW] = useState(0);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(([e]) => e && setW(Math.floor(e.contentRect.width)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, w];
}

function useFmt(kind: MeasureKind, currency: string | null) {
  const { locale } = useI18n();
  return useMemo(
    () => ({
      full: (v: number | null) => formatValue(locale, v, kind, currency),
      short: (v: number | null) => formatValue(locale, v, kind, currency, true),
    }),
    [locale, kind, currency],
  );
}

function Tooltip({ x, y, width, children }: { x: number; y: number; width: number; children: ReactNode }) {
  const left = Math.min(Math.max(x, 70), Math.max(70, width - 70));
  return (
    <div
      role="status"
      className="pointer-events-none absolute z-10 -translate-x-1/2 -translate-y-full rounded-md border border-border bg-surface-raised px-2.5 py-1.5 text-[12px] whitespace-nowrap shadow-pop"
      style={{ left, top: Math.max(y - 8, 18) }}
    >
      {children}
    </div>
  );
}

/* ------------------------------------------------------------------ KPI */

export function Kpi({
  total,
  previous,
  kind,
  currency,
  spark,
  compareLabel,
}: {
  total: string | null;
  previous: string | null;
  kind: MeasureKind;
  currency: string | null;
  spark?: (number | null)[];
  compareLabel?: string;
}) {
  const { t, locale } = useI18n();
  const d = delta(total, previous, kind);
  const Icon = !d || d.change === 0 ? ArrowRight : d.change > 0 ? ArrowUpRight : ArrowDownRight;
  return (
    <div className="flex h-full flex-col justify-between gap-3">
      <div className="font-mono text-[30px] leading-none font-medium tracking-tight tabular-nums" title={formatValue(locale, total, kind, currency)}>
        {formatValue(locale, total, kind, currency, true)}
      </div>
      <div className="flex items-end justify-between gap-3">
        {previous !== null ? (
          <div className="min-w-0 text-[12px] text-ink-muted">
            {d ? (
              <span className={cn("inline-flex items-center gap-0.5 font-medium", d.change > 0 ? "text-success" : d.change < 0 ? "text-danger" : "text-ink-muted")}>
                <Icon className="size-3.5" aria-hidden />
                {d.change > 0 ? "+" : ""}
                {new Intl.NumberFormat(intlLocale[locale], { maximumFractionDigits: 1 }).format(d.change)}
                {d.points ? ` ${t("an.pts")}` : "%"}
              </span>
            ) : (
              <span>{t("an.noBaseline")}</span>
            )}{" "}
            <span className="text-ink-subtle">
              {t("an.vs")} {formatValue(locale, previous, kind, currency, true)}
              {compareLabel ? ` · ${compareLabel}` : ""}
            </span>
          </div>
        ) : (
          <span />
        )}
        {spark && spark.length > 1 && <Sparkline values={spark} />}
      </div>
    </div>
  );
}

function Sparkline({ values }: { values: (number | null)[] }) {
  const w = 96;
  const h = 28;
  const vs = values.map((v) => v ?? 0);
  const max = Math.max(...vs, 0);
  const min = Math.min(...vs, 0);
  const span = max - min || 1;
  const pts = vs.map((v, i) => `${(i / (vs.length - 1)) * (w - 4) + 2},${h - 2 - ((v - min) / span) * (h - 4)}`).join(" ");
  return (
    <svg width={w} height={h} viewBox={`0 0 ${w} ${h}`} aria-hidden className="shrink-0">
      <polyline points={pts} fill="none" stroke="var(--series-1)" strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />
    </svg>
  );
}

/* ------------------------------------------------- line / column (vertical) */

const PAD = { top: 12, right: 8, bottom: 22, left: 44 };

type Band = { value: number; lower: number; upper: number; label: string; short: string };

export function VerticalChart({
  data,
  kind,
  currency,
  onPick,
  mode,
  height,
  forecast,
}: ChartProps & { mode: "line" | "column"; height: number; forecast?: Band[] }) {
  const { t } = useI18n();
  const [ref, width] = useWidth<HTMLDivElement>();
  const fmt = useFmt(kind, currency);
  const [hover, setHover] = useState<number | null>(null);
  const all = data.length + (forecast?.length ?? 0);
  const values = [...data.map((d) => d.value ?? 0), ...(forecast ?? []).flatMap((f) => [f.upper, f.lower])];
  const ticks = niceTicks(Math.min(0, ...values), Math.max(0, ...values));
  const yMin = ticks[0] ?? 0;
  const yMax = ticks[ticks.length - 1] ?? 1;
  const plotW = Math.max(0, width - PAD.left - PAD.right);
  const plotH = height - PAD.top - PAD.bottom;
  const step = all > 0 ? plotW / all : 0;
  const x = (i: number) => PAD.left + step * i + step / 2;
  const y = (v: number) => PAD.top + plotH - ((v - yMin) / (yMax - yMin || 1)) * plotH;
  const labelEvery = Math.max(1, Math.ceil((all * 56) / Math.max(plotW, 1)));
  const labels = [...data.map((d) => d.short), ...(forecast ?? []).map((f) => f.short)];
  const barW = Math.max(2, Math.min(36, step - 2));
  const line = data.map((d, i) => `${x(i)},${y(d.value ?? 0)}`).join(" ");
  const fLine = forecast?.length ? [`${x(data.length - 1)},${y(data[data.length - 1]?.value ?? 0)}`, ...forecast.map((f, i) => `${x(data.length + i)},${y(f.value)}`)].join(" ") : "";
  const band = forecast?.length
    ? [
        ...forecast.map((f, i) => `${x(data.length + i)},${y(f.upper)}`),
        ...forecast.map((f, i) => `${x(data.length + i)},${y(f.lower)}`).reverse(),
      ].join(" ")
    : "";
  const hd = hover === null ? undefined : data[hover];
  const hf = hover === null || !forecast ? undefined : forecast[hover - data.length];
  const hovered = hd ? { kind: "d" as const, d: hd } : hf ? { kind: "f" as const, f: hf } : null;

  return (
    <div ref={ref} className="relative w-full" style={{ height }} onMouseLeave={() => setHover(null)}>
      {width > 0 && (
        <svg width={width} height={height} role="img" aria-label={t("an.chartAria")} className="block overflow-visible">
          {ticks.map((tk) => (
            <g key={tk}>
              <line x1={PAD.left} x2={width - PAD.right} y1={y(tk)} y2={y(tk)} stroke="var(--border)" strokeWidth={1} strokeDasharray={tk === 0 ? undefined : "2 3"} />
              <text x={PAD.left - 6} y={y(tk)} dy="0.32em" textAnchor="end" className="fill-ink-subtle text-[10.5px] tabular-nums">
                {fmt.short(tk)}
              </text>
            </g>
          ))}
          {labels.map((l, i) =>
            i % labelEvery === 0 ? (
              <text key={i} x={x(i)} y={height - 6} textAnchor="middle" className={cn("text-[10.5px]", i >= data.length ? "fill-ink-subtle italic" : "fill-ink-subtle")}>
                {l}
              </text>
            ) : null,
          )}
          {band && <polygon points={band} fill="var(--series-1)" opacity={0.14} />}
          {mode === "column"
            ? data.map((d, i) => {
                const v = d.value ?? 0;
                const top = y(Math.max(v, 0));
                const h = Math.max(Math.abs(y(v) - y(0)), v === 0 ? 0 : 1);
                return (
                  <rect key={d.id} x={x(i) - barW / 2} y={top} width={barW} height={h} rx={Math.min(4, barW / 2)} fill="var(--series-1)" opacity={hover === null || hover === i ? 1 : 0.55} />
                );
              })
            : data.length > 0 && <polyline points={line} fill="none" stroke="var(--series-1)" strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />}
          {fLine && <polyline points={fLine} fill="none" stroke="var(--series-1)" strokeWidth={2} strokeDasharray="5 4" strokeLinecap="round" />}
          {mode === "line" && data.length <= 40 && data.map((d, i) => <circle key={d.id} cx={x(i)} cy={y(d.value ?? 0)} r={hover === i ? 4.5 : 2.5} fill="var(--series-1)" stroke="var(--surface)" strokeWidth={2} />)}
          {hover !== null && mode === "line" && <line x1={x(hover)} x2={x(hover)} y1={PAD.top} y2={PAD.top + plotH} stroke="var(--border-strong)" strokeWidth={1} />}
          {/* Hit targets wider than the marks. */}
          {Array.from({ length: all }, (_, i) => (
            <rect
              key={i}
              x={x(i) - step / 2}
              y={PAD.top}
              width={Math.max(step, 1)}
              height={plotH}
              fill="transparent"
              className={cn(onPick && data[i]?.drill && "cursor-pointer")}
              onMouseEnter={() => setHover(i)}
              onClick={() => {
                const d = data[i];
                if (d?.drill) onPick?.(d);
              }}
            />
          ))}
        </svg>
      )}
      {hovered && hover !== null && (
        <Tooltip x={x(hover)} y={y(hovered.kind === "d" ? Math.max(hovered.d.value ?? 0, 0) : hovered.f.upper)} width={width}>
          {hovered.kind === "d" ? (
            <>
              <div className="text-ink-muted">{hovered.d.label}</div>
              <div className="font-mono font-medium tabular-nums">{fmt.full(hovered.d.value)}</div>
            </>
          ) : (
            <>
              <div className="text-ink-muted">
                {hovered.f.label} · {t("an.forecast")}
              </div>
              <div className="font-mono font-medium tabular-nums">{fmt.full(hovered.f.value)}</div>
              <div className="text-[11px] text-ink-subtle tabular-nums">
                {t("an.range95")}: {fmt.short(hovered.f.lower)} – {fmt.short(hovered.f.upper)}
              </div>
            </>
          )}
        </Tooltip>
      )}
    </div>
  );
}

/* ------------------------------------------------------------- horizontal bars */

export function Bars({ data, kind, currency, onPick, other }: ChartProps & { other?: number | null }) {
  const { t } = useI18n();
  const fmt = useFmt(kind, currency);
  const max = Math.max(...data.map((d) => Math.abs(d.value ?? 0)), Math.abs(other ?? 0), 0) || 1;
  const rows = other ? [...data, { id: "__other", label: t("an.other"), short: t("an.other"), value: other, drill: null }] : data;
  return (
    <ul className="flex flex-col gap-1.5">
      {rows.map((d) => {
        const pct = (Math.abs(d.value ?? 0) / max) * 100;
        const body = (
          <>
            <span className="w-[38%] min-w-0 truncate text-left text-[12.5px] text-ink">{d.label}</span>
            <span className="relative h-2.5 flex-1 rounded-full bg-surface-sunken">
              <span className="absolute inset-y-0 left-0 rounded-full" style={{ width: `${Math.max(pct, d.value ? 1.5 : 0)}%`, background: d.id === "__other" ? "var(--series-other)" : "var(--series-1)" }} />
            </span>
            <span className="w-20 shrink-0 text-right font-mono text-[12px] tabular-nums">{fmt.short(d.value)}</span>
          </>
        );
        return (
          <li key={d.id}>
            {onPick && d.drill ? (
              <button type="button" title={`${d.label}: ${fmt.full(d.value)}`} className="flex w-full items-center gap-3 rounded-md px-1 py-1 hover:bg-surface-sunken" onClick={() => onPick(d)}>
                {body}
              </button>
            ) : (
              <div className="flex items-center gap-3 px-1 py-1" title={`${d.label}: ${fmt.full(d.value)}`}>
                {body}
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/* ------------------------------------------------------------------- donut */

const SERIES = Array.from({ length: 8 }, (_, i) => `var(--series-${i + 1})`);

export function Donut({ data, kind, currency, onPick, other, colorIndex }: ChartProps & { other?: number | null; colorIndex: (d: Datum, i: number) => number }) {
  const { t } = useI18n();
  const fmt = useFmt(kind, currency);
  const [hover, setHover] = useState<string | null>(null);
  // Six slices at most; the rest folds into "other" so colours never cycle.
  const shown = data.filter((d) => (d.value ?? 0) > 0).slice(0, 6);
  const folded = data.filter((d) => (d.value ?? 0) > 0).slice(6).reduce((s, d) => s + (d.value ?? 0), 0) + (other ?? 0);
  const slices = [
    ...shown.map((d, i) => ({ d, color: SERIES[colorIndex(d, i) % 8] })),
    ...(folded > 0 ? [{ d: { id: "__other", label: t("an.other"), short: t("an.other"), value: folded, drill: null } as Datum, color: "var(--series-other)" }] : []),
  ];
  const total = slices.reduce((s, x) => s + (x.d.value ?? 0), 0);
  const r = 52;
  const sw = 18;
  const c = 2 * Math.PI * r;
  let acc = 0;
  return (
    <div className="flex h-full flex-col items-center gap-4 sm:flex-row sm:items-center">
      <svg width={140} height={140} viewBox="0 0 140 140" role="img" aria-label={t("an.chartAria")} className="shrink-0">
        <circle cx={70} cy={70} r={r} fill="none" stroke="var(--surface-sunken)" strokeWidth={sw} />
        {total > 0 &&
          slices.map(({ d, color }) => {
            const frac = (d.value ?? 0) / total;
            const len = Math.max(frac * c - (slices.length > 1 ? 2 : 0), 0.5);
            const el = (
              <circle
                key={d.id}
                cx={70}
                cy={70}
                r={r}
                fill="none"
                stroke={color}
                strokeWidth={hover === d.id ? sw + 4 : sw}
                strokeDasharray={`${len} ${c - len}`}
                strokeDashoffset={-acc}
                transform="rotate(-90 70 70)"
                className={cn("transition-[stroke-width]", onPick && d.drill && "cursor-pointer")}
                onMouseEnter={() => setHover(d.id)}
                onMouseLeave={() => setHover(null)}
                onClick={() => d.drill && onPick?.(d)}
              >
                <title>{`${d.label}: ${fmt.full(d.value)}`}</title>
              </circle>
            );
            acc += frac * c;
            return el;
          })}
        <text x={70} y={66} textAnchor="middle" className="fill-ink font-mono text-[15px] font-medium tabular-nums">
          {fmt.short(total)}
        </text>
        <text x={70} y={84} textAnchor="middle" className="fill-ink-subtle text-[10.5px]">
          {t("an.total")}
        </text>
      </svg>
      <ul className="flex w-full min-w-0 flex-col gap-1">
        {slices.map(({ d, color }) => (
          <li key={d.id}>
            <button
              type="button"
              disabled={!onPick || !d.drill}
              onMouseEnter={() => setHover(d.id)}
              onMouseLeave={() => setHover(null)}
              onClick={() => d.drill && onPick?.(d)}
              className={cn("flex w-full items-center gap-2 rounded px-1 py-0.5 text-left text-[12.5px] enabled:hover:bg-surface-sunken", hover === d.id && "bg-surface-sunken")}
            >
              <span className="size-2.5 shrink-0 rounded-[3px]" style={{ background: color }} aria-hidden />
              <span className="min-w-0 flex-1 truncate">{d.label}</span>
              <span className="font-mono text-[12px] tabular-nums">{fmt.short(d.value)}</span>
              <span className="w-10 text-right text-[11.5px] text-ink-subtle tabular-nums">{total ? Math.round(((d.value ?? 0) / total) * 100) : 0}%</span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

/* ------------------------------------------------------------------- funnel */

const RAMP = Array.from({ length: 5 }, (_, i) => `var(--ramp-${5 - i})`);

export function Funnel({ data, kind, currency, onPick }: ChartProps) {
  const fmt = useFmt(kind, currency);
  const max = Math.max(...data.map((d) => d.value ?? 0), 0) || 1;
  return (
    <ul className="flex flex-col gap-1.5">
      {data.map((d, i) => {
        const pct = Math.max(((d.value ?? 0) / max) * 100, 2);
        const color = RAMP[Math.min(4, Math.floor((i / Math.max(data.length - 1, 1)) * 4))];
        return (
          <li key={d.id}>
            <button
              type="button"
              disabled={!onPick || !d.drill}
              onClick={() => d.drill && onPick?.(d)}
              title={`${d.label}: ${fmt.full(d.value)}`}
              className="grid w-full grid-cols-[minmax(0,34%)_1fr_auto] items-center gap-3 rounded-md px-1 py-1 text-left enabled:hover:bg-surface-sunken"
            >
              <span className="truncate text-[12.5px]">{d.label}</span>
              <span className="flex h-6 items-center justify-center">
                <span className="h-full rounded-[4px]" style={{ width: `${pct}%`, background: color }} />
              </span>
              <span className="w-20 text-right font-mono text-[12px] tabular-nums">{fmt.short(d.value)}</span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

/* -------------------------------------------------------------------- table */

export function DataTable({ data, kind, currency, onPick, other, totalLabel, total }: ChartProps & { other?: number | null; total?: number | null; totalLabel?: string }) {
  const { t } = useI18n();
  const fmt = useFmt(kind, currency);
  const sum = total ?? null;
  return (
    <div className="overflow-x-auto">
      <table className="w-full text-[12.5px]">
        <thead>
          <tr className="border-b border-border text-left text-[11px] font-medium tracking-wide text-ink-subtle uppercase">
            <th className="py-1.5 pr-3 font-medium">{t("an.bucket")}</th>
            <th className="py-1.5 text-right font-medium">{t("an.value")}</th>
            {kind !== "percent" && sum ? <th className="w-14 py-1.5 text-right font-medium">%</th> : null}
          </tr>
        </thead>
        <tbody>
          {data.map((d) => (
            <tr key={d.id} className="border-b border-border/60 last:border-0">
              <td className="max-w-0 truncate py-1.5 pr-3">
                {onPick && d.drill ? (
                  <button type="button" className="truncate text-left hover:text-accent hover:underline" onClick={() => onPick(d)}>
                    {d.label}
                  </button>
                ) : (
                  d.label
                )}
              </td>
              <td className="py-1.5 text-right font-mono tabular-nums">{fmt.full(d.value)}</td>
              {kind !== "percent" && sum ? <td className="py-1.5 text-right text-ink-subtle tabular-nums">{Math.round(((d.value ?? 0) / sum) * 1000) / 10}</td> : null}
            </tr>
          ))}
          {other ? (
            <tr className="border-b border-border/60">
              <td className="py-1.5 text-ink-muted">{t("an.other")}</td>
              <td className="py-1.5 text-right font-mono tabular-nums">{fmt.full(other)}</td>
              {sum ? <td className="py-1.5 text-right text-ink-subtle tabular-nums">{Math.round((other / sum) * 1000) / 10}</td> : null}
            </tr>
          ) : null}
        </tbody>
        {sum !== null && kind !== "percent" && (
          <tfoot>
            <tr className="border-t border-border-strong font-medium">
              <td className="py-1.5">{totalLabel ?? t("an.total")}</td>
              <td className="py-1.5 text-right font-mono tabular-nums">{fmt.full(sum)}</td>
              <td />
            </tr>
          </tfoot>
        )}
      </table>
    </div>
  );
}
