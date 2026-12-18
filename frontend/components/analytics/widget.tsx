"use client";

import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import Link from "next/link";
import { Download, ExternalLink, Eye, List, Lock, MoreHorizontal, Pencil, Table2, Trash2 } from "lucide-react";

import { Pager } from "@/components/crm/pager";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert } from "@/components/ui/field";
import { SkeletonRows } from "@/components/ui/page";
import type { DrillPage, Forecast, QueryResult, RangePreset, Spec, SourceInfo, Viz } from "@/lib/api";
import { catalogLabel, formatValue, isGrain, num, pointLabel, recordHref, saveBlob, timeLabel, withRange } from "@/lib/analytics";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { ApiError } from "@/lib/api";
import { actionError, toFormErrors } from "@/lib/form";
import { intlLocale, useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

import { Bars, DataTable, Donut, Funnel, Kpi, VerticalChart, type Datum } from "./charts";

export const HEIGHTS: Record<number, number> = { 1: 150, 2: 330, 3: 510 };

/** A small popover menu of actions. */
export function Menu({ label, children }: { label: string; children: (close: () => void) => ReactNode }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => ref.current && !ref.current.contains(e.target as Node) && setOpen(false);
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);
  return (
    <div ref={ref} className="relative">
      <Button variant="ghost" size="icon" aria-label={label} aria-expanded={open} aria-haspopup="menu" onClick={() => setOpen((o) => !o)}>
        <MoreHorizontal className="size-4" />
      </Button>
      {open && (
        <div role="menu" className="absolute right-0 z-20 mt-1 min-w-[200px] rounded-lg border border-border bg-surface-raised p-1 shadow-pop">
          {children(() => setOpen(false))}
        </div>
      )}
    </div>
  );
}

export function MenuItem({ icon: Icon, children, onClick, danger }: { icon: typeof Pencil; children: ReactNode; onClick: () => void; danger?: boolean }) {
  return (
    <button
      type="button"
      role="menuitem"
      onClick={onClick}
      className={cn("flex w-full items-center gap-2.5 rounded-md px-2.5 py-1.5 text-left text-[13px] hover:bg-surface-sunken", danger ? "text-danger" : "text-ink")}
    >
      <Icon className="size-4 shrink-0 opacity-70" aria-hidden />
      {children}
    </button>
  );
}

/** A widget's data: a query result or a forecast. */
export type WidgetData = { kind: "query"; q: QueryResult } | { kind: "forecast"; f: Forecast };
type Loaded = WidgetData;

/** Fetches and draws one widget's data. */
export function useWidgetData(spec: Spec, viz: Viz, enabled = true) {
  const { api, active } = useCompany();
  const key = JSON.stringify({ spec, viz });
  const fetcher = useCallback(async (): Promise<Loaded> => {
    const s = JSON.parse(key).spec as Spec;
    if (viz === "forecast") return { kind: "forecast", f: await api<Forecast>("/api/v1/analytics/forecast", { method: "POST", body: { spec: s, horizon: 3 } }) };
    return { kind: "query", q: await api<QueryResult>("/api/v1/analytics/query", { method: "POST", body: s }) };
  }, [api, key, viz]);
  return useResource(active && enabled ? fetcher : null);
}

export function toData(q: QueryResult, locale: Parameters<typeof pointLabel>[2], t: Parameters<typeof pointLabel>[3]): Datum[] {
  return q.points.map((p, i) => ({
    id: `${p.key ?? "__none"}:${i}`,
    label: pointLabel(p, q.group_by, locale, t),
    short: pointLabel(p, q.group_by, locale, t, true),
    value: num(p.value),
    drill: q.group_by ? { bucket: p.key, none: p.key === null } : null,
  }));
}

export function WidgetBody({
  spec,
  viz,
  height,
  source,
  asTable,
  onPick,
  snapshot,
}: {
  spec: Spec;
  viz: Viz;
  height: number;
  source?: SourceInfo;
  asTable?: boolean;
  onPick?: (d: Datum | null) => void;
  /** Draw these numbers instead of fetching (e.g. what an answer was based on). */
  snapshot?: WidgetData;
}) {
  const { t, locale } = useI18n();
  const live = useWidgetData(spec, viz, !snapshot);
  const res: { data?: WidgetData | null; error?: unknown } = snapshot ? { data: snapshot } : live;
  if (res.error) {
    const unavailable = res.error instanceof ApiError && res.error.status === 503;
    return (
      <div className="flex h-full items-center">
        <Alert tone={unavailable ? "info" : "danger"}>{unavailable ? t("an.forecastUnavailable") : actionError(res.error, t("an.loadFailed"))}</Alert>
      </div>
    );
  }
  if (!res.data) return <SkeletonRows rows={height > 200 ? 4 : 2} />;
  const pick = onPick ? (d: Datum) => onPick(d) : undefined;

  if (res.data.kind === "forecast") {
    const f = res.data.f;
    const grain = "month" as const;
    const data: Datum[] = f.history.map((p, i) => ({
      id: `${p.key}:${i}`,
      label: timeLabel(locale, p.key!, grain),
      short: timeLabel(locale, p.key!, grain, true),
      value: num(p.value),
      drill: { bucket: p.key, none: false },
    }));
    const bands = f.forecast.map((p) => ({ ...p, label: timeLabel(locale, p.key, grain), short: timeLabel(locale, p.key, grain, true) }));
    if (asTable) {
      return (
        <div className="h-full overflow-y-auto">
          <DataTable data={[...data, ...bands.map((b, i) => ({ id: `f${i}`, label: `${b.label} (${t("an.forecast")})`, short: b.short, value: b.value, drill: null }))]} kind={f.kind} currency={f.currency} onPick={pick} />
        </div>
      );
    }
    return (
      <div className="flex h-full flex-col">
        <VerticalChart mode="line" data={data} forecast={bands} kind={f.kind} currency={f.currency} onPick={pick} height={height - 30} />
        <div className="mt-1 flex flex-wrap items-center gap-x-4 gap-y-1 text-[11.5px] text-ink-muted">
          <span className="inline-flex items-center gap-1.5">
            <span className="h-0.5 w-4 rounded bg-[var(--series-1)]" aria-hidden />
            {t("an.actual")}
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span className="h-0 w-4 border-t-2 border-dashed border-[var(--series-1)]" aria-hidden />
            {t("an.forecast")}
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span className="h-2.5 w-4 rounded-sm bg-[var(--series-1)] opacity-20" aria-hidden />
            {t("an.range95")}
          </span>
          {f.mape !== null && <span className="text-ink-subtle">{t("an.mape", { n: f.mape })}</span>}
        </div>
      </div>
    );
  }

  const q = res.data.q;
  const data = toData(q, locale, t);
  const other = num(q.other);
  const total = num(q.total);
  const props = { data, kind: q.kind, currency: q.currency, onPick: pick };
  const empty = q.group_by ? data.every((d) => !d.value) && !other : total === null;

  if (viz === "kpi") {
    return (
      <button type="button" className="block h-full w-full text-left" disabled={!onPick} onClick={() => onPick?.(null)} aria-label={t("an.viewRecords")}>
        <Kpi total={q.total} previous={q.previous} kind={q.kind} currency={q.currency} spark={isGrain(q.group_by) ? data.map((d) => d.value) : undefined} />
      </button>
    );
  }
  if (empty) {
    return <div className="flex h-full items-center justify-center text-[13px] text-ink-subtle">{t("an.noData")}</div>;
  }
  if (asTable || viz === "table") {
    return (
      <div className="h-full overflow-y-auto">
        <DataTable {...props} other={other} total={q.group_by && source?.measures.find((m) => m.key === spec.measure)?.additive !== false ? total : null} />
      </div>
    );
  }
  switch (viz) {
    case "line":
    case "column":
      return <VerticalChart {...props} mode={viz} height={height} />;
    case "bar":
      return (
        <div className="h-full overflow-y-auto">
          <Bars {...props} other={other} />
        </div>
      );
    case "donut": {
      const dim = source?.dims.find((d) => d.key === q.group_by);
      return <Donut {...props} other={other} colorIndex={(d, i) => (dim?.values.length ? Math.max(0, dim.values.indexOf(d.drill?.bucket ?? "")) : i)} />;
    }
    case "funnel":
      return (
        <div className="h-full overflow-y-auto">
          <Funnel {...props} />
        </div>
      );
    default:
      return null;
  }
}

/** A line describing what a widget measures. */
export function useSpecSummary(spec: Spec): string {
  const { t } = useI18n();
  const parts = [catalogLabel(t, "source", spec.source), catalogLabel(t, "measure", spec.measure)];
  parts.push(spec.range.preset === "custom" ? `${spec.range.from ?? ""} – ${spec.range.to ?? ""}` : catalogLabel(t, "range", spec.range.preset));
  if (spec.filters?.length) parts.push(t("an.filtersN", { n: spec.filters.length }));
  return parts.join(" · ");
}

export function WidgetCard({
  title,
  spec,
  viz,
  height,
  available,
  source,
  range,
  editing,
  actions,
  onEdit,
  onRemove,
}: {
  title: string;
  spec: Spec;
  viz: Viz;
  height: number;
  available: boolean;
  source?: SourceInfo;
  range: RangePreset | null;
  editing?: ReactNode;
  actions?: boolean;
  onEdit?: () => void;
  onRemove?: () => void;
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [asTable, setAsTable] = useState(false);
  const [drill, setDrill] = useState<{ bucket: string | null; none: boolean; label: string } | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const effective = useMemo(() => (viz === "forecast" ? spec : withRange(spec, range)), [spec, range, viz]);
  const summary = useSpecSummary(effective);

  const exportCsv = async (what: "summary" | "records") => {
    setErr(null);
    try {
      const blob = await api<Blob>("/api/v1/analytics/export", { method: "POST", body: { what, spec: effective }, responseType: "blob" });
      saveBlob(blob, `${title.replace(/[^\p{L}\p{N}]+/gu, "-").toLowerCase() || "widget"}-${what}.csv`);
    } catch (e) {
      setErr(actionError(e, t("an.exportFailed")));
    }
  };

  const bodyHeight = (HEIGHTS[height] ?? 150) - 58;
  return (
    <section className="flex h-full flex-col rounded-xl border border-border bg-surface shadow-card" style={{ minHeight: HEIGHTS[height] ?? 150 }} aria-label={title}>
      <header className="flex items-start justify-between gap-2 px-4 pt-3">
        <div className="min-w-0">
          <h3 className="truncate text-[13.5px] font-semibold tracking-[-0.005em]">{title}</h3>
          <p className="truncate text-[11.5px] text-ink-subtle" title={summary}>
            {summary}
          </p>
        </div>
        {editing ??
          (actions !== false && available && (
            <Menu label={t("an.widgetActions")}>
              {(close) => (
                <>
                  <MenuItem
                    icon={List}
                    onClick={() => {
                      close();
                      setDrill({ bucket: null, none: false, label: title });
                    }}
                  >
                    {t("an.viewRecords")}
                  </MenuItem>
                  {viz !== "kpi" && viz !== "table" && (
                    <MenuItem
                      icon={asTable ? Eye : Table2}
                      onClick={() => {
                        close();
                        setAsTable((v) => !v);
                      }}
                    >
                      {asTable ? t("an.showChart") : t("an.showTable")}
                    </MenuItem>
                  )}
                  {viz !== "forecast" && (
                    <MenuItem
                      icon={Download}
                      onClick={() => {
                        close();
                        void exportCsv("summary");
                      }}
                    >
                      {t("an.exportSummary")}
                    </MenuItem>
                  )}
                  <MenuItem
                    icon={Download}
                    onClick={() => {
                      close();
                      void exportCsv("records");
                    }}
                  >
                    {t("an.exportRecords")}
                  </MenuItem>
                  {onEdit && (
                    <MenuItem
                      icon={Pencil}
                      onClick={() => {
                        close();
                        onEdit();
                      }}
                    >
                      {t("an.editWidget")}
                    </MenuItem>
                  )}
                  {onRemove && (
                    <MenuItem
                      icon={Trash2}
                      danger
                      onClick={() => {
                        close();
                        onRemove();
                      }}
                    >
                      {t("an.removeWidget")}
                    </MenuItem>
                  )}
                </>
              )}
            </Menu>
          ))}
      </header>
      <div className="min-h-0 flex-1 px-4 pt-2 pb-3">
        {err && (
          <div className="mb-2">
            <Alert tone="danger">{err}</Alert>
          </div>
        )}
        {available ? (
          <WidgetBody
            spec={effective}
            viz={viz}
            height={bodyHeight}
            source={source}
            asTable={asTable}
            onPick={(d) => setDrill(d ? { bucket: d.drill?.bucket ?? null, none: d.drill?.none ?? false, label: `${title} · ${d.label}` } : { bucket: null, none: false, label: title })}
          />
        ) : (
          <div className="flex h-full flex-col items-center justify-center gap-1.5 text-center text-[12.5px] text-ink-subtle">
            <Lock className="size-4" aria-hidden />
            {t("an.noAccess")}
          </div>
        )}
      </div>
      {drill && (
        <DrillSheet
          spec={viz === "forecast" ? { ...effective, group_by: "month" } : effective}
          bucket={drill.bucket}
          none={drill.none}
          title={drill.label}
          onClose={() => setDrill(null)}
          onExport={() => exportCsv("records")}
        />
      )}
    </section>
  );
}

/** The records behind a widget or one of its buckets. */
export function DrillSheet({
  spec,
  bucket,
  none,
  title,
  onClose,
  onExport,
}: {
  spec: Spec;
  bucket: string | null;
  none: boolean;
  title: string;
  onClose: () => void;
  onExport: () => void;
}) {
  const { t, locale } = useI18n();
  const { api, active } = useCompany();
  const [page, setPage] = useState(1);
  const fetcher = useCallback(
    () =>
      api<DrillPage>("/api/v1/analytics/drill", {
        method: "POST",
        body: { spec, bucket: none ? null : bucket, bucket_none: none, page, per_page: 25 },
      }),
    [api, spec, bucket, none, page],
  );
  const res = useResource(active ? fetcher : null);
  const d = res.data;
  return (
    <Dialog
      open
      side
      onClose={onClose}
      title={title}
      description={d ? t("an.recordsN", { n: d.total }) : undefined}
      footer={
        <Button variant="secondary" onClick={onExport} disabled={!d || d.total === 0}>
          <Download className="size-4" />
          {t("an.exportRecords")}
        </Button>
      }
    >
      {res.error ? (
        <Alert tone="danger">{toFormErrors(res.error).form}</Alert>
      ) : !d ? (
        <SkeletonRows rows={6} />
      ) : d.data.length === 0 ? (
        <p className="py-8 text-center text-[13px] text-ink-subtle">{t("an.noRecords")}</p>
      ) : (
        <>
          <ul className="divide-y divide-border">
            {d.data.map((r) => {
              const href = recordHref(d.record, r.id);
              return (
                <li key={r.id} className="flex items-center gap-3 py-2.5">
                  <div className="min-w-0 flex-1">
                    {href ? (
                      <Link href={href} className="inline-flex max-w-full items-center gap-1 truncate text-[13.5px] font-medium hover:text-accent">
                        <span className="truncate">{r.title ?? t("an.untitled")}</span>
                        <ExternalLink className="size-3 shrink-0 opacity-60" aria-hidden />
                      </Link>
                    ) : (
                      <span className="truncate text-[13.5px] font-medium">{r.title}</span>
                    )}
                    <div className="truncate text-[12px] text-ink-subtle">
                      {[r.person, r.date ? new Intl.DateTimeFormat(intlLocale[locale], { dateStyle: "medium", timeZone: "UTC" }).format(new Date(`${r.date}T00:00:00Z`)) : null]
                        .filter(Boolean)
                        .join(" · ") || "—"}
                    </div>
                  </div>
                  {r.value !== null && <span className="shrink-0 font-mono text-[12.5px] tabular-nums">{formatValue(locale, r.value, d.kind, null)}</span>}
                </li>
              );
            })}
          </ul>
          <div className="mt-4">
            <Pager page={d.page} perPage={d.per_page} total={d.total} onPage={setPage} />
          </div>
        </>
      )}
    </Dialog>
  );
}

