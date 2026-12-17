"use client";

import { useEffect, useState } from "react";
import { ArrowDown, ArrowUp, Plus, Trash2 } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { Condition, ConditionOp, CustomField, FieldType, FormatRule, FormatTone, Member, ViewConfig } from "@/lib/api";
import { cn } from "@/lib/cn";
import { BUILTIN_COLUMNS, needsValue, opsFor, swap, TONES, toneClass } from "@/lib/custom";
import { useI18n, type MessageKey } from "@/lib/i18n";

export type ColumnKind = FieldType | "builtin_text" | "builtin_number" | "builtin_date" | "builtin_owner";

/** Label and kind of a column (a field or a built-in). */
export function useColumns(fields: CustomField[], withBuiltins = true) {
  const { t } = useI18n();
  const builtins: { key: string; label: string; kind: ColumnKind }[] = [
    { key: "number", label: t("custom.col.number"), kind: "builtin_number" },
    { key: "title", label: t("custom.col.title"), kind: "builtin_text" },
    { key: "owner", label: t("custom.col.owner"), kind: "builtin_owner" },
    { key: "created_at", label: t("custom.col.created"), kind: "builtin_date" },
    { key: "updated_at", label: t("custom.col.updated"), kind: "builtin_date" },
  ];
  const list = [...(withBuiltins ? builtins : []), ...fields.filter((f) => !f.archived_at).map((f) => ({ key: f.key, label: f.label, kind: f.field_type as ColumnKind, field: f }))];
  return list as { key: string; label: string; kind: ColumnKind; field?: CustomField }[];
}

export function opsForKind(k: ColumnKind): ConditionOp[] {
  if (k === "builtin_owner") return ["eq", "neq", "empty", "not_empty"];
  if (k === "builtin_text") return opsFor("text");
  return opsFor(k);
}

/** The value input for a condition on a column. */
export function ConditionValue({
  kind,
  field,
  op,
  value,
  onChange,
  members,
  label,
}: {
  kind: ColumnKind;
  field?: CustomField;
  op: ConditionOp;
  value: unknown;
  onChange: (v: unknown) => void;
  members: Member[];
  label: string;
}) {
  const { t } = useI18n();
  if (!needsValue(op)) return <span />;
  const str = value === undefined || value === null ? "" : String(value);
  const choices = field?.options.choices;
  if (op === "in" && choices) {
    const list = Array.isArray(value) ? (value as string[]) : [];
    return (
      <div className="flex flex-wrap gap-1" role="group" aria-label={label}>
        {choices.map((c) => {
          const on = list.includes(c.value);
          return (
            <button
              key={c.value}
              type="button"
              aria-pressed={on}
              onClick={() => onChange(on ? list.filter((x) => x !== c.value) : [...list, c.value])}
              className={cn("h-7 rounded-full border px-2.5 text-[12.5px]", on ? "border-accent bg-accent-soft text-accent" : "border-border text-ink-muted")}
            >
              {c.label}
            </button>
          );
        })}
      </div>
    );
  }
  if (choices)
    return (
      <Select aria-label={label} value={str} onChange={(e) => onChange(e.target.value)} className="h-8 text-[13px]">
        <option value="">{t("custom.value.choose")}</option>
        {choices.map((c) => (
          <option key={c.value} value={c.value}>
            {c.label}
          </option>
        ))}
      </Select>
    );
  if (kind === "boolean")
    return (
      <Select aria-label={label} value={value === false ? "false" : "true"} onChange={(e) => onChange(e.target.value === "true")} className="h-8 text-[13px]">
        <option value="true">{t("custom.value.yes")}</option>
        <option value="false">{t("custom.value.no")}</option>
      </Select>
    );
  if (kind === "user" || kind === "builtin_owner")
    return (
      <Select aria-label={label} value={str} onChange={(e) => onChange(e.target.value)} className="h-8 text-[13px]">
        <option value="">{t("custom.value.choose")}</option>
        {members.map((m) => (
          <option key={m.user_id} value={m.user_id}>
            {m.display_name || m.full_name}
          </option>
        ))}
      </Select>
    );
  if (kind === "date" || kind === "datetime" || kind === "builtin_date")
    return <Input aria-label={label} type="date" value={str.slice(0, 10)} onChange={(e) => onChange(e.target.value)} className="h-8 text-[13px]" />;
  const numeric = kind === "number" || kind === "currency" || kind === "percent" || kind === "formula" || kind === "builtin_number";
  return (
    <Input
      aria-label={label}
      inputMode={numeric ? "decimal" : undefined}
      value={str}
      onChange={(e) => onChange(numeric && e.target.value.trim() !== "" && Number.isFinite(Number(e.target.value)) ? Number(e.target.value) : e.target.value)}
      className="h-8 text-[13px]"
    />
  );
}

export function ConditionRow<C extends Condition>({ c, onChange, onRemove, columns, members, children }: { c: C; onChange: (c: C) => void; onRemove: () => void; columns: ReturnType<typeof useColumns>; members: Member[]; children?: React.ReactNode }) {
  const { t } = useI18n();
  const col = columns.find((x) => x.key === c.field) ?? columns[0]!;
  const ops = opsForKind(col.kind);
  return (
    <li className="rounded-md border border-border p-2.5">
      <div className="grid gap-2 sm:grid-cols-[1fr_1fr_1fr_auto]">
        <Select aria-label={t("custom.view.column")} value={c.field} onChange={(e) => onChange({ ...c, field: e.target.value, op: opsForKind(columns.find((x) => x.key === e.target.value)!.kind)[0] ?? "eq", value: null })} className="h-8 text-[13px]">
          {columns.map((x) => (
            <option key={x.key} value={x.key}>
              {x.label}
            </option>
          ))}
        </Select>
        <Select aria-label={t("custom.view.op")} value={ops.includes(c.op) ? c.op : ops[0]} onChange={(e) => onChange({ ...c, op: e.target.value as ConditionOp, value: e.target.value === "in" ? [] : c.value })} className="h-8 text-[13px]">
          {ops.map((o) => (
            <option key={o} value={o}>
              {t(`custom.op.${o}` as MessageKey)}
            </option>
          ))}
        </Select>
        <ConditionValue kind={col.kind} field={col.field} op={c.op} value={c.value} onChange={(v) => onChange({ ...c, value: v })} members={members} label={t("custom.view.value")} />
        <Button variant="ghost" size="icon" className="size-8" aria-label={t("custom.view.removeRule")} onClick={onRemove}>
          <Trash2 className="size-4" aria-hidden />
        </Button>
      </div>
      {children}
    </li>
  );
}

/** Columns, filters, sort and conditional formatting of a record list. */
export function ViewDialog({
  open,
  config,
  fields,
  members,
  onClose,
  onApply,
}: {
  open: boolean;
  config: ViewConfig;
  fields: CustomField[];
  members: Member[];
  onClose: () => void;
  onApply: (c: ViewConfig) => void;
}) {
  const { t } = useI18n();
  const columns = useColumns(fields);
  const [c, setC] = useState<ViewConfig>(config);
  useEffect(() => {
    if (open) setC(config);
  }, [open, config]);
  const shown = c.columns;
  const toggle = (k: string) => setC((p) => ({ ...p, columns: p.columns.includes(k) ? p.columns.filter((x) => x !== k) : [...p.columns, k] }));
  const moveCol = (i: number, d: -1 | 1) =>
    setC((p) => {
      return { ...p, columns: swap(p.columns, i, i + d) };
    });
  const firstFilterable = columns.find((x) => !BUILTIN_COLUMNS.includes(x.key as never)) ?? columns[1]!;

  return (
    <Dialog
      open={open}
      onClose={onClose}
      side
      title={t("custom.view.customise")}
      description={t("custom.view.customiseHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button
            variant="primary"
            onClick={() => {
              onApply({ ...c, filters: c.filters.filter((f) => !needsValue(f.op) || (f.value !== null && f.value !== "" && !(Array.isArray(f.value) && f.value.length === 0))) });
              onClose();
            }}
          >
            {t("custom.view.apply")}
          </Button>
        </>
      }
    >
      <div className="space-y-7">
        <section>
          <h3 className="mb-2 text-[13px] font-semibold">{t("custom.view.columns")}</h3>
          <ul className="space-y-1">
            {shown.map((k, i) => (
              <li key={k} className="flex items-center gap-1 rounded-md bg-surface-sunken py-1 pr-1 pl-3 text-[13px]">
                <span className="min-w-0 flex-1 truncate">{columns.find((x) => x.key === k)?.label ?? k}</span>
                <Button variant="ghost" size="icon" className="size-7" aria-label={t("custom.build.moveUp", { label: k })} disabled={i === 0} onClick={() => moveCol(i, -1)}>
                  <ArrowUp className="size-3.5" aria-hidden />
                </Button>
                <Button variant="ghost" size="icon" className="size-7" aria-label={t("custom.build.moveDown", { label: k })} disabled={i === shown.length - 1} onClick={() => moveCol(i, 1)}>
                  <ArrowDown className="size-3.5" aria-hidden />
                </Button>
                <Button variant="ghost" size="icon" className="size-7" aria-label={t("custom.view.hideColumn", { label: k })} onClick={() => toggle(k)}>
                  <Trash2 className="size-3.5" aria-hidden />
                </Button>
              </li>
            ))}
          </ul>
          <div className="mt-2 flex flex-wrap gap-1.5">
            {columns
              .filter((x) => !shown.includes(x.key))
              .map((x) => (
                <button key={x.key} type="button" onClick={() => toggle(x.key)} disabled={shown.length >= 30} className="inline-flex h-7 items-center gap-1 rounded-full border border-border px-2.5 text-[12.5px] text-ink-muted hover:border-border-strong hover:text-ink">
                  <Plus className="size-3" aria-hidden />
                  {x.label}
                </button>
              ))}
          </div>
        </section>

        <section>
          <h3 className="mb-2 text-[13px] font-semibold">{t("custom.view.filters")}</h3>
          {c.filters.length === 0 && <p className="mb-2 text-[12.5px] text-ink-subtle">{t("custom.view.noFilters")}</p>}
          <ul className="space-y-2">
            {c.filters.map((f, i) => (
              <ConditionRow
                key={i}
                c={f}
                columns={columns}
                members={members}
                onChange={(n) => setC((p) => ({ ...p, filters: p.filters.map((x, j) => (j === i ? n : x)) }))}
                onRemove={() => setC((p) => ({ ...p, filters: p.filters.filter((_, j) => j !== i) }))}
              />
            ))}
          </ul>
          <Button variant="ghost" size="sm" className="mt-1.5" disabled={c.filters.length >= 20} onClick={() => setC((p) => ({ ...p, filters: [...p.filters, { field: firstFilterable.key, op: opsForKind(firstFilterable.kind)[0] ?? "eq", value: null }] }))}>
            <Plus className="size-3.5" aria-hidden />
            {t("custom.view.addFilter")}
          </Button>
        </section>

        <section>
          <h3 className="mb-2 text-[13px] font-semibold">{t("custom.view.sort")}</h3>
          <div className="grid gap-2 sm:grid-cols-2">
            <Select aria-label={t("custom.view.sortBy")} value={c.sort?.field ?? ""} onChange={(e) => setC((p) => ({ ...p, sort: e.target.value ? { field: e.target.value, dir: p.sort?.dir ?? "asc" } : null }))}>
              <option value="">{t("custom.view.newestFirst")}</option>
              {columns.map((x) => (
                <option key={x.key} value={x.key}>
                  {x.label}
                </option>
              ))}
            </Select>
            {c.sort && (
              <Select aria-label={t("custom.view.direction")} value={c.sort.dir} onChange={(e) => setC((p) => ({ ...p, sort: p.sort && { ...p.sort, dir: e.target.value as "asc" | "desc" } }))}>
                <option value="asc">{t("custom.view.asc")}</option>
                <option value="desc">{t("custom.view.desc")}</option>
              </Select>
            )}
          </div>
        </section>

        <section>
          <h3 className="mb-1 text-[13px] font-semibold">{t("custom.view.formatting")}</h3>
          <p className="mb-2 text-[12.5px] text-ink-subtle">{t("custom.view.formattingHint")}</p>
          <ul className="space-y-2">
            {c.formatting.map((r, i) => (
              <ConditionRow<FormatRule>
                key={i}
                c={r}
                columns={columns}
                members={members}
                onChange={(n) => setC((p) => ({ ...p, formatting: p.formatting.map((x, j) => (j === i ? n : x)) }))}
                onRemove={() => setC((p) => ({ ...p, formatting: p.formatting.filter((_, j) => j !== i) }))}
              >
                <div className="mt-2 flex flex-wrap items-center gap-2">
                  <div role="radiogroup" aria-label={t("custom.view.tone")} className="flex gap-1">
                    {TONES.map((tone: FormatTone) => (
                      <button
                        key={tone}
                        type="button"
                        role="radio"
                        aria-checked={r.tone === tone}
                        onClick={() => setC((p) => ({ ...p, formatting: p.formatting.map((x, j) => (j === i ? { ...x, tone } : x)) }))}
                        className={cn("h-6 rounded px-2 text-[11.5px] font-medium", toneClass[tone], r.tone === tone && "ring-2 ring-ink/60")}
                      >
                        {t(`custom.tone.${tone}` as MessageKey)}
                      </button>
                    ))}
                  </div>
                  <label className="ml-auto flex items-center gap-1.5 text-[12.5px]">
                    <input type="checkbox" className="size-3.5 accent-[var(--accent)]" checked={r.whole_row} onChange={(e) => setC((p) => ({ ...p, formatting: p.formatting.map((x, j) => (j === i ? { ...x, whole_row: e.target.checked } : x)) }))} />
                    {t("custom.view.wholeRow")}
                  </label>
                </div>
              </ConditionRow>
            ))}
          </ul>
          <Button
            variant="ghost"
            size="sm"
            className="mt-1.5"
            disabled={c.formatting.length >= 20}
            onClick={() => setC((p) => ({ ...p, formatting: [...p.formatting, { field: firstFilterable.key, op: opsForKind(firstFilterable.kind)[0] ?? "eq", value: null, tone: "green", whole_row: false }] }))}
          >
            <Plus className="size-3.5" aria-hidden />
            {t("custom.view.addRule")}
          </Button>
        </section>
      </div>
    </Dialog>
  );
}
