"use client";

import { useCallback, useEffect, useMemo, useState } from "react";
import { ChartColumn, ChartLine, ChartNoAxesColumnIncreasing, Filter as FilterIcon, Gauge, PieChart, Plus, Sheet, Sparkles, Trash2, TrendingUp } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { AnalyticsFilter, QueryResult, RangePreset, SourceInfo, Spec, Viz } from "@/lib/api";
import { ENUM_LABELS, GRAINS, PRESETS, VIZ, WIDTHS, catalogLabel, fitsViz, groupingFor, isGrain } from "@/lib/analytics";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

import { HEIGHTS, WidgetBody } from "./widget";

export type WidgetDraft = { title: string; viz: Viz; spec: Spec; width: number; height: number };

const VIZ_ICON: Record<Viz, typeof Gauge> = {
  kpi: Gauge,
  line: ChartLine,
  column: ChartColumn,
  bar: ChartNoAxesColumnIncreasing,
  donut: PieChart,
  funnel: FilterIcon,
  table: Sheet,
  forecast: TrendingUp,
};

/** Options for filtering on a dimension: its fixed values, or the values found in the data. */
function DimValueSelect({ spec, dim, value, onChange, id }: { spec: Spec; dim: SourceInfo["dims"][number]; value: string | null; onChange: (v: string | null) => void; id: string }) {
  const { t } = useI18n();
  const { api, active } = useCompany();
  const fetcher = useCallback(
    () =>
      api<QueryResult>("/api/v1/analytics/query", {
        method: "POST",
        body: { source: spec.source, measure: "count", range: { preset: "all_time" }, group_by: dim.key, limit: 50, filters: [], compare: false },
      }),
    [api, spec.source, dim.key],
  );
  const found = useResource(active && dim.values.length === 0 ? fetcher : null);
  const options: { v: string; label: string }[] = dim.values.length
    ? dim.values.map((v) => ({ v, label: ENUM_LABELS[v] ? t(ENUM_LABELS[v]) : v }))
    : (found.data?.points ?? []).filter((p) => p.key !== null).map((p) => ({ v: p.key!, label: p.label ?? p.key! }));
  return (
    <Select id={id} value={value ?? "__none"} onChange={(e) => onChange(e.target.value === "__none" ? null : e.target.value)}>
      {dim.person && <option value="me">{t("an.me")}</option>}
      {options.map((o) => (
        <option key={o.v} value={o.v}>
          {o.label}
        </option>
      ))}
      <option value="__none">{t("an.none")}</option>
      {value && value !== "me" && !options.some((o) => o.v === value) && <option value={value}>{value}</option>}
    </Select>
  );
}

export function WidgetEditor({
  initial,
  catalog,
  onClose,
  onSave,
}: {
  initial: WidgetDraft | null;
  catalog: SourceInfo[];
  onClose: () => void;
  onSave: (d: WidgetDraft) => Promise<void>;
}) {
  const { t } = useI18n();
  const first = catalog[0];
  const [d, setD] = useState<WidgetDraft>(
    () =>
      initial ?? {
        title: "",
        viz: "kpi",
        spec: { source: first?.key ?? "leads", measure: "count", date_field: null, range: { preset: "last_30_days" }, group_by: null, filters: [], limit: null, compare: true },
        width: 3,
        height: 1,
      },
  );
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | undefined>();
  const source = catalog.find((s) => s.key === d.spec.source);
  const measure = source?.measures.find((m) => m.key === d.spec.measure);
  const setSpec = (patch: Partial<Spec>) => setD((x) => ({ ...x, spec: { ...x.spec, ...patch } }));

  // Debounce the preview so typing does not fire a query per keystroke.
  const [preview, setPreview] = useState(d);
  useEffect(() => {
    const h = setTimeout(() => setPreview(d), 350);
    return () => clearTimeout(h);
  }, [d]);
  const previewOk = !!source && fitsViz(preview.viz, preview.spec.group_by, source.measures.find((m) => m.key === preview.spec.measure)?.kind);

  const autoTitle = useMemo(() => {
    if (!source) return "";
    const m = catalogLabel(t, "measure", d.spec.measure);
    const s = catalogLabel(t, "source", d.spec.source);
    const g = d.spec.group_by ? ` · ${isGrain(d.spec.group_by) ? catalogLabel(t, "grain", d.spec.group_by) : catalogLabel(t, "dim", d.spec.group_by)}` : "";
    return `${s}: ${m}${g}`;
  }, [d.spec, source, t]);

  const changeSource = (key: string) => {
    const s = catalog.find((x) => x.key === key);
    setD((x) => ({ ...x, spec: { ...x.spec, source: key, measure: "count", date_field: null, filters: [], group_by: groupingFor(x.viz, isGrain(x.spec.group_by) ? x.spec.group_by : null, s) } }));
  };
  const changeViz = (viz: Viz) => {
    setD((x) => ({
      ...x,
      viz,
      width: viz === "kpi" ? Math.min(x.width, 4) : Math.max(x.width, 4),
      height: viz === "kpi" ? 1 : Math.max(x.height, 2),
      spec: {
        ...x.spec,
        group_by: groupingFor(viz, x.spec.group_by, source),
        measure: viz === "forecast" && measure?.kind === "percent" ? "count" : x.spec.measure,
        range: viz === "forecast" ? { preset: "last_12_months" } : x.spec.range,
      },
    }));
  };
  const setFilter = (i: number, f: AnalyticsFilter | null) =>
    setSpec({ filters: f ? d.spec.filters.map((x, j) => (j === i ? f : x)) : d.spec.filters.filter((_, j) => j !== i) });

  const groupOptions = [
    { v: "", label: t("an.noGrouping") },
    ...GRAINS.map((g) => ({ v: g, label: catalogLabel(t, "grain", g) })),
    ...(source?.dims ?? []).map((dim) => ({ v: dim.key, label: catalogLabel(t, "dim", dim.key) })),
  ].filter((o) => fitsViz(d.viz, o.v || null, measure?.kind));

  const save = async () => {
    setBusy(true);
    setErrors({});
    setFormError(undefined);
    try {
      await onSave({ ...d, title: d.title.trim() || autoTitle });
    } catch (e) {
      const f = toFormErrors(e);
      setErrors(f.fields);
      setFormError(f.form ?? Object.values(f.fields)[0]);
    } finally {
      setBusy(false);
    }
  };

  if (!source) {
    return (
      <Dialog open side onClose={onClose} title={t("an.addWidget")}>
        <Alert tone="info">{t("an.noSources")}</Alert>
      </Dialog>
    );
  }

  return (
    <Dialog
      open
      side
      className="max-w-[760px]"
      onClose={onClose}
      title={initial ? t("an.editWidget") : t("an.addWidget")}
      description={t("an.editorHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={save} disabled={busy}>
            {initial ? t("common.save") : t("an.addWidget")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-5">
        {formError && <Alert tone="danger">{formError}</Alert>}

        <div>
          <div className="mb-1.5 text-[13px] font-medium">{t("an.chartType")}</div>
          <div className="grid grid-cols-4 gap-1.5 sm:grid-cols-8" role="radiogroup" aria-label={t("an.chartType")}>
            {VIZ.map((v) => {
              const Icon = VIZ_ICON[v];
              return (
                <button
                  key={v}
                  type="button"
                  role="radio"
                  aria-checked={d.viz === v}
                  onClick={() => changeViz(v)}
                  className={cn(
                    "flex flex-col items-center gap-1 rounded-lg border px-1 py-2 text-[11.5px] transition-colors",
                    d.viz === v ? "border-accent bg-accent-soft text-ink" : "border-border text-ink-muted hover:border-border-strong hover:text-ink",
                  )}
                >
                  <Icon className="size-4" aria-hidden />
                  {catalogLabel(t, "viz", v)}
                </button>
              );
            })}
          </div>
        </div>

        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("an.f.source")} htmlFor="w-source">
            <Select id="w-source" value={d.spec.source} onChange={(e) => changeSource(e.target.value)}>
              {catalog.map((s) => (
                <option key={s.key} value={s.key}>
                  {catalogLabel(t, "source", s.key)}
                </option>
              ))}
            </Select>
          </Field>
          <Field label={t("an.f.measure")} htmlFor="w-measure" error={errors.measure}>
            <Select id="w-measure" value={d.spec.measure} onChange={(e) => setSpec({ measure: e.target.value })}>
              {source.measures
                .filter((m) => d.viz !== "forecast" || m.kind !== "percent")
                .map((m) => (
                  <option key={m.key} value={m.key}>
                    {catalogLabel(t, "measure", m.key)}
                  </option>
                ))}
            </Select>
          </Field>
          <Field label={t("an.f.groupBy")} htmlFor="w-group" error={errors.group_by ?? errors.viz}>
            <Select id="w-group" value={d.spec.group_by ?? ""} onChange={(e) => setSpec({ group_by: e.target.value || null })}>
              {groupOptions.map((o) => (
                <option key={o.v} value={o.v}>
                  {o.label}
                </option>
              ))}
            </Select>
          </Field>
          <Field label={t("an.f.dateField")} htmlFor="w-date">
            <Select id="w-date" value={d.spec.date_field ?? source.dates[0]} onChange={(e) => setSpec({ date_field: e.target.value === source.dates[0] ? null : e.target.value })}>
              {source.dates.map((k) => (
                <option key={k} value={k}>
                  {catalogLabel(t, "date", k)}
                </option>
              ))}
            </Select>
          </Field>
          <Field label={t("an.f.range")} htmlFor="w-range" error={errors.range}>
            <Select id="w-range" value={d.spec.range.preset} onChange={(e) => setSpec({ range: { ...d.spec.range, preset: e.target.value as RangePreset } })}>
              {PRESETS.map((p) => (
                <option key={p} value={p}>
                  {catalogLabel(t, "range", p)}
                </option>
              ))}
            </Select>
          </Field>
          {d.spec.range.preset === "custom" ? (
            <div className="grid grid-cols-2 gap-2">
              <Field label={t("an.from")} htmlFor="w-from">
                <Input id="w-from" type="date" value={d.spec.range.from ?? ""} onChange={(e) => setSpec({ range: { ...d.spec.range, from: e.target.value || null } })} />
              </Field>
              <Field label={t("an.to")} htmlFor="w-to">
                <Input id="w-to" type="date" value={d.spec.range.to ?? ""} onChange={(e) => setSpec({ range: { ...d.spec.range, to: e.target.value || null } })} />
              </Field>
            </div>
          ) : d.spec.group_by && !isGrain(d.spec.group_by) ? (
            <Field label={t("an.f.limit")} htmlFor="w-limit" error={errors.limit}>
              <Select id="w-limit" value={String(d.spec.limit ?? 10)} onChange={(e) => setSpec({ limit: Number(e.target.value) })}>
                {[5, 6, 8, 10, 12, 15, 20, 30, 50].map((n) => (
                  <option key={n} value={n}>
                    {t("an.topN", { n })}
                  </option>
                ))}
              </Select>
            </Field>
          ) : (
            <label className="flex items-center gap-2 self-end pb-2 text-[13px]">
              <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={d.spec.compare} disabled={d.spec.range.preset === "all_time"} onChange={(e) => setSpec({ compare: e.target.checked })} />
              {t("an.f.compare")}
            </label>
          )}
        </div>

        <div>
          <div className="mb-1.5 flex items-center justify-between">
            <span className="text-[13px] font-medium">{t("an.f.filters")}</span>
            <Button
              variant="ghost"
              size="sm"
              disabled={d.spec.filters.length >= 10}
              onClick={() => {
                const first = source.dims[0];
                if (first) setSpec({ filters: [...d.spec.filters, { dim: first.key, op: "is", value: first.values[0] ?? (first.person ? "me" : null) }] });
              }}
            >
              <Plus className="size-4" />
              {t("an.addFilter")}
            </Button>
          </div>
          {d.spec.filters.length === 0 ? (
            <p className="text-[12.5px] text-ink-subtle">{t("an.noFilters")}</p>
          ) : (
            <ul className="flex flex-col gap-2">
              {d.spec.filters.map((f, i) => {
                const dim = source.dims.find((x) => x.key === f.dim) ?? source.dims[0];
                if (!dim) return null;
                return (
                  <li key={i} className="grid grid-cols-[1fr_auto_1fr_auto] items-center gap-2">
                    <Select
                      aria-label={t("an.f.field")}
                      value={f.dim}
                      onChange={(e) => {
                        const nd = source.dims.find((x) => x.key === e.target.value)!;
                        setFilter(i, { dim: nd.key, op: f.op ?? "is", value: nd.values[0] ?? (nd.person ? "me" : null) });
                      }}
                    >
                      {source.dims.map((x) => (
                        <option key={x.key} value={x.key}>
                          {catalogLabel(t, "dim", x.key)}
                        </option>
                      ))}
                    </Select>
                    <Select aria-label={t("an.f.operator")} value={f.op ?? "is"} onChange={(e) => setFilter(i, { ...f, op: e.target.value as "is" | "is_not" })}>
                      <option value="is">{t("an.op.is")}</option>
                      <option value="is_not">{t("an.op.isNot")}</option>
                    </Select>
                    <DimValueSelect id={`w-filter-${i}`} spec={d.spec} dim={dim} value={f.value} onChange={(v) => setFilter(i, { ...f, value: v })} />
                    <Button variant="ghost" size="icon" aria-label={t("an.removeFilter")} onClick={() => setFilter(i, null)}>
                      <Trash2 className="size-4" />
                    </Button>
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        <div className="grid gap-4 sm:grid-cols-[1fr_auto_auto]">
          <Field label={t("an.f.title")} htmlFor="w-title" error={errors.title} hint={d.title.trim() ? undefined : t("an.titleHint", { title: autoTitle })}>
            <Input id="w-title" value={d.title} maxLength={120} placeholder={autoTitle} onChange={(e) => setD((x) => ({ ...x, title: e.target.value }))} />
          </Field>
          <Field label={t("an.f.width")} htmlFor="w-width">
            <Select id="w-width" value={String(d.width)} onChange={(e) => setD((x) => ({ ...x, width: Number(e.target.value) }))}>
              {WIDTHS.map((w) => (
                <option key={w} value={w}>
                  {t(`an.width.${w}` as "an.width.3")}
                </option>
              ))}
            </Select>
          </Field>
          <Field label={t("an.f.height")} htmlFor="w-height">
            <Select id="w-height" value={String(d.height)} onChange={(e) => setD((x) => ({ ...x, height: Number(e.target.value) }))}>
              {[1, 2, 3].map((h) => (
                <option key={h} value={h}>
                  {t(`an.height.${h}` as "an.height.1")}
                </option>
              ))}
            </Select>
          </Field>
        </div>

        <div>
          <div className="mb-1.5 flex items-center gap-1.5 text-[13px] font-medium">
            <Sparkles className="size-3.5 text-accent" aria-hidden />
            {t("an.preview")}
          </div>
          <div className="rounded-xl border border-dashed border-border-strong bg-canvas p-4" style={{ height: HEIGHTS[preview.height] ?? 150 }}>
            {previewOk ? (
              <WidgetBody spec={preview.spec} viz={preview.viz} height={(HEIGHTS[preview.height] ?? 150) - 34} source={source} />
            ) : (
              <p className="flex h-full items-center justify-center text-[12.5px] text-ink-subtle">{t("an.previewNeedsGrouping")}</p>
            )}
          </div>
        </div>
      </div>
    </Dialog>
  );
}
