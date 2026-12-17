"use client";

import { useMemo } from "react";
import { Calculator } from "lucide-react";

import { CustomerPicker } from "@/components/sales/customer-picker";
import { Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { CustomField, Member, ModuleDetail, RecordData, RefLabel } from "@/lib/api";
import { cn } from "@/lib/cn";
import { derive, isVisible, toApiValue, toLocalDateTime } from "@/lib/custom";
import { fieldMessage } from "@/lib/form";
import { useI18n } from "@/lib/i18n";

import { FieldValue } from "./field-value";
import { RecordPicker } from "./record-picker";

export type Labels = Record<string, { label: string; sub?: string }>;

const textareaClass =
  "w-full resize-y rounded-md border border-border bg-surface-raised px-3 py-2 text-[13.5px] leading-6 outline-none focus:border-accent focus:ring-2 focus:ring-accent/20 aria-[invalid]:border-danger";

/** Stored values → what the inputs hold. */
export function toFormValues(fields: CustomField[], data: RecordData): RecordData {
  const out: RecordData = {};
  for (const f of fields) {
    const v = data[f.key];
    if (v === undefined || v === null) continue;
    if (f.field_type === "datetime" && typeof v === "string") out[f.key] = toLocalDateTime(v);
    else if (typeof v === "number") out[f.key] = String(v);
    else out[f.key] = v;
  }
  return out;
}

/** Labels of linked records, customers and people, from a response's refs. */
export function labelsFrom(refs: Record<string, RefLabel>): Labels {
  return Object.fromEntries(Object.entries(refs).map(([id, r]) => [id, { label: r.label, sub: r.sub }]));
}

/** What to send: every editable field (create) or only changed ones (edit). */
export function buildPatch(fields: CustomField[], values: RecordData, before?: RecordData): RecordData {
  const patch: RecordData = {};
  for (const f of fields) {
    if (f.archived_at || f.field_type === "formula") continue;
    const v = toApiValue(f, values[f.key]);
    if (before) {
      const was = toApiValue(f, before[f.key]);
      if (JSON.stringify(was ?? null) === JSON.stringify(v ?? null)) continue;
    } else if (v === null) continue;
    patch[f.key] = v;
  }
  return patch;
}

/** The module's form, laid out in its sections, with live formulas and conditional fields. */
export function RecordForm({
  module,
  values,
  onChange,
  errors,
  labels,
  onLabel,
  members,
  selfId,
  idPrefix = "rf",
}: {
  module: ModuleDetail;
  values: RecordData;
  onChange: (key: string, value: unknown) => void;
  errors: Record<string, string>;
  labels: Labels;
  onLabel: (id: string, l: { label: string; sub?: string }) => void;
  members: Member[];
  selfId?: string;
  idPrefix?: string;
}) {
  const { t } = useI18n();
  const fields = useMemo(() => module.fields.filter((f) => !f.archived_at), [module.fields]);
  const derived = useMemo(() => derive(fields, values), [fields, values]);
  const sections = useMemo(() => {
    const placed = new Set(module.layout.flatMap((s) => s.fields));
    const extra = fields.filter((f) => !placed.has(f.key)).map((f) => f.key);
    const list = module.layout.map((s) => ({ ...s, fields: s.fields.filter((k) => fields.some((f) => f.key === k)) }));
    if (extra.length) list.push({ title: null, columns: 2, fields: extra });
    return list.filter((s) => s.fields.length > 0);
  }, [module.layout, fields]);

  if (fields.length === 0) return <p className="text-[13px] text-ink-muted">{t("custom.record.noFields")}</p>;

  return (
    <div className="space-y-6">
      {sections.map((s, i) => (
        <fieldset key={i} className="min-w-0">
          {s.title && <legend className="mb-3 text-[12px] font-semibold tracking-wide text-ink-subtle uppercase">{s.title}</legend>}
          <div className={cn("grid gap-4", s.columns === 2 && "sm:grid-cols-2")}>
            {s.fields.map((k) => {
              const f = fields.find((x) => x.key === k)!;
              if (!isVisible(f, derived)) return null;
              const id = `${idPrefix}-${f.key}`;
              const label = f.required ? `${f.label} *` : f.label;
              const err = fieldMessage(f.label, errors[`data.${f.key}`]);
              const wide = s.columns === 2 && (f.field_type === "textarea" || f.field_type === "multi_select");
              return (
                <Field key={f.key} label={label} htmlFor={id} error={err} hint={f.help_text ?? undefined} className={cn(wide && "sm:col-span-2")}>
                  <FieldInput f={f} id={id} value={values[f.key]} derived={derived[f.key]} invalid={!!err} onChange={(v) => onChange(f.key, v)} labels={labels} onLabel={onLabel} members={members} selfId={selfId} />
                </Field>
              );
            })}
          </div>
        </fieldset>
      ))}
    </div>
  );
}

function FieldInput({
  f,
  id,
  value,
  derived,
  invalid,
  onChange,
  labels,
  onLabel,
  members,
  selfId,
}: {
  f: CustomField;
  id: string;
  value: unknown;
  derived: unknown;
  invalid: boolean;
  onChange: (v: unknown) => void;
  labels: Labels;
  onLabel: (id: string, l: { label: string; sub?: string }) => void;
  members: Member[];
  selfId?: string;
}) {
  const { t } = useI18n();
  const o = f.options;
  const str = typeof value === "string" ? value : value === undefined || value === null ? "" : String(value);
  switch (f.field_type) {
    case "formula":
      return (
        <div id={id} className="flex h-9 items-center gap-2 rounded-md border border-dashed border-border bg-surface-sunken px-3 text-[13.5px]" aria-live="polite">
          <Calculator className="size-3.5 shrink-0 text-ink-subtle" aria-hidden />
          <FieldValue field={f} value={derived} />
          <span className="ml-auto truncate font-mono text-[11px] text-ink-subtle" title={o.formula}>
            = {o.formula}
          </span>
        </div>
      );
    case "textarea":
      return <textarea id={id} rows={4} value={str} maxLength={o.max_length ?? 10000} aria-invalid={invalid || undefined} onChange={(e) => onChange(e.target.value)} className={textareaClass} />;
    case "number":
    case "currency":
    case "percent": {
      const places = f.field_type === "currency" ? 2 : (o.decimals ?? 2);
      return (
        <div className="relative">
          <Input
            id={id}
            inputMode="decimal"
            value={str}
            invalid={invalid}
            onChange={(e) => onChange(e.target.value)}
            className={cn("font-mono tabular-nums", (f.field_type === "currency" && o.currency) || f.field_type === "percent" ? "pr-12" : undefined)}
            placeholder={places === 0 ? "0" : `0.${"0".repeat(places)}`}
          />
          {f.field_type === "currency" && o.currency && <span className="pointer-events-none absolute top-1/2 right-3 -translate-y-1/2 font-mono text-[12px] text-ink-subtle">{o.currency}</span>}
          {f.field_type === "percent" && <span className="pointer-events-none absolute top-1/2 right-3 -translate-y-1/2 text-[12px] text-ink-subtle">%</span>}
        </div>
      );
    }
    case "date":
      return <Input id={id} type="date" value={str} invalid={invalid} onChange={(e) => onChange(e.target.value)} />;
    case "datetime":
      return <Input id={id} type="datetime-local" value={str} invalid={invalid} onChange={(e) => onChange(e.target.value)} />;
    case "boolean":
      return (
        <label className="flex h-9 items-center gap-2 text-[13.5px]">
          <input id={id} type="checkbox" checked={value === true} onChange={(e) => onChange(e.target.checked)} className="size-4 accent-[var(--accent)]" aria-invalid={invalid || undefined} />
          {t("custom.value.yes")}
        </label>
      );
    case "select":
      return (
        <Select id={id} value={str} invalid={invalid} onChange={(e) => onChange(e.target.value)}>
          <option value="">{t("custom.value.choose")}</option>
          {(o.choices ?? []).map((c) => (
            <option key={c.value} value={c.value}>
              {c.label}
            </option>
          ))}
        </Select>
      );
    case "multi_select": {
      const list = Array.isArray(value) ? (value as string[]) : [];
      return (
        <div id={id} role="group" className="flex flex-wrap gap-1.5">
          {(o.choices ?? []).map((c) => {
            const on = list.includes(c.value);
            return (
              <button
                key={c.value}
                type="button"
                aria-pressed={on}
                onClick={() => onChange(on ? list.filter((x) => x !== c.value) : [...list, c.value])}
                className={cn(
                  "inline-flex h-8 items-center gap-1.5 rounded-full border px-3 text-[13px] transition-colors",
                  on ? "border-accent bg-accent-soft font-medium text-accent" : "border-border bg-surface-raised text-ink-muted hover:border-border-strong",
                )}
              >
                {c.color && <span className="size-2 rounded-full" style={{ backgroundColor: c.color }} aria-hidden />}
                {c.label}
              </button>
            );
          })}
        </div>
      );
    }
    case "email":
      return <Input id={id} type="email" autoComplete="off" value={str} invalid={invalid} onChange={(e) => onChange(e.target.value)} />;
    case "phone":
      return <Input id={id} type="tel" value={str} invalid={invalid} onChange={(e) => onChange(e.target.value)} className="font-mono" />;
    case "url":
      return <Input id={id} type="url" placeholder="https://" value={str} invalid={invalid} onChange={(e) => onChange(e.target.value)} />;
    case "user": {
      const known = members.some((m) => m.user_id === str);
      return (
        <Select id={id} value={str} invalid={invalid} onChange={(e) => onChange(e.target.value)}>
          <option value="">{t("custom.value.nobody")}</option>
          {str && !known && <option value={str}>{labels[str]?.label ?? "—"}</option>}
          {members.map((m) => (
            <option key={m.user_id} value={m.user_id}>
              {m.display_name || m.full_name}
            </option>
          ))}
        </Select>
      );
    }
    case "relation": {
      const picked = str ? { id: str, label: labels[str]?.label ?? "—", sub: labels[str]?.sub } : null;
      if (o.target === "customer")
        return (
          <CustomerPicker
            id={id}
            value={picked ? { id: picked.id, name: picked.label } : null}
            invalid={invalid}
            onChange={(c) => {
              if (c) onLabel(c.id, { label: c.name });
              onChange(c?.id ?? "");
            }}
          />
        );
      return (
        <RecordPicker
          id={id}
          moduleId={o.module_id ?? ""}
          value={picked}
          invalid={invalid}
          exclude={selfId}
          onChange={(r) => {
            if (r) onLabel(r.id, { label: r.label, sub: r.sub });
            onChange(r?.id ?? "");
          }}
        />
      );
    }
    default:
      return <Input id={id} value={str} maxLength={o.max_length ?? 500} invalid={invalid} onChange={(e) => onChange(e.target.value)} />;
  }
}
