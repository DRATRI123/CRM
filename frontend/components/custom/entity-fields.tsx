"use client";

import { useCallback, useEffect, useMemo, useState } from "react";
import Link from "next/link";
import { CheckSquare, Contact, KanbanSquare, Magnet, Plus, Settings2, SlidersHorizontal, X, type LucideIcon } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Dialog } from "@/components/ui/dialog";
import type { Condition, CustomField, EntityFields, EntityKey, Member, RecordData, RefLabel } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { isVisible, needsValue, sectionsOf } from "@/lib/custom";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

import { FieldValue } from "./field-value";
import { buildPatch, labelsFrom, RecordForm, toFormValues, type Labels } from "./record-form";
import { ConditionRow, opsForKind, useColumns } from "./view-dialog";

/** Built-in record types that take custom fields, with their icon, name and list page. */
export const ENTITY_META: Record<EntityKey, { icon: LucideIcon; label: MessageKey; href: string }> = {
  lead: { icon: Magnet, label: "custom.entity.name.lead", href: "/crm/leads" },
  customer: { icon: Contact, label: "custom.entity.name.customer", href: "/crm/customers" },
  opportunity: { icon: KanbanSquare, label: "custom.entity.name.opportunity", href: "/sales/pipeline" },
  task: { icon: CheckSquare, label: "custom.entity.name.task", href: "/work/tasks" },
};

/** A built-in record type's custom fields and layout (empty until defined). */
export function useEntityFields(entity: EntityKey) {
  const { api, active } = useCompany();
  const fetcher = useCallback(() => api<EntityFields>(`/api/v1/custom/entities/${entity}`), [api, entity]);
  const res = useResource(active ? fetcher : null);
  return res.data;
}

type Saved = { custom_data: RecordData; custom_refs?: Record<string, RefLabel> };

/**
 * Form state for a record's custom values. Call `reset` when the form opens
 * (with the record being edited, or nothing for a new one); `patch()` gives
 * what to send as `custom` — every value on create, only changes on edit.
 */
export function useCustomForm(def: EntityFields | undefined) {
  const [saved, setSaved] = useState<Saved | null>(null);
  const [edits, setEdits] = useState<RecordData>({});
  const [labels, setLabels] = useState<Labels>({});
  const fields = useMemo(() => def?.fields ?? [], [def]);
  const before = useMemo(() => toFormValues(fields, saved?.custom_data ?? {}), [fields, saved]);
  const values = useMemo(() => ({ ...before, ...edits }), [before, edits]);
  const reset = useCallback((record: Saved | null) => {
    setSaved(record);
    setEdits({});
    setLabels(labelsFrom(record?.custom_refs ?? {}));
  }, []);
  const set = useCallback((key: string, v: unknown) => setEdits((e) => ({ ...e, [key]: v })), []);
  const onLabel = useCallback((id: string, l: { label: string; sub?: string }) => setLabels((x) => ({ ...x, [id]: l })), []);
  const patch = useCallback((): RecordData | undefined => {
    if (fields.length === 0) return undefined;
    const p = buildPatch(fields, values, saved ? before : undefined);
    return saved && Object.keys(p).length === 0 ? undefined : p;
  }, [fields, values, saved, before]);
  return { values, set, labels, onLabel, reset, patch };
}

/** The custom fields block inside a record's create/edit form. */
export function CustomFieldsSection({
  def,
  form,
  errors,
  members,
  idPrefix,
}: {
  def: EntityFields | undefined;
  form: ReturnType<typeof useCustomForm>;
  errors: Record<string, string>;
  members: Member[];
  idPrefix: string;
}) {
  const { t } = useI18n();
  if (!def || def.fields.length === 0) return null;
  return (
    <div className="border-t border-border pt-5">
      <h3 className="mb-4 text-[13px] font-semibold">{t("custom.entity.section")}</h3>
      <RecordForm
        module={def}
        values={form.values}
        onChange={form.set}
        errors={errors}
        labels={form.labels}
        onLabel={form.onLabel}
        members={members}
        idPrefix={idPrefix}
        errorPrefix="custom"
      />
    </div>
  );
}

/** Read-only custom values on a record's page, laid out like its form. */
export function CustomFieldsCard({ entity, record }: { entity: EntityKey; record: Saved }) {
  const { t } = useI18n();
  const def = useEntityFields(entity);
  if (!def || def.fields.length === 0) return null;
  const data = record.custom_data ?? {};
  const sections = sectionsOf(def.fields, def.layout);
  return (
    <Card className="p-5">
      <div className="mb-4 flex items-center justify-between gap-3">
        <h2 className="text-[14px] font-semibold">{t("custom.entity.section")}</h2>
        {def.can_manage && (
          <Link href={`/modules/build?m=${entity}`} className="inline-flex items-center gap-1 text-[12.5px] text-ink-muted hover:text-ink">
            <Settings2 className="size-3.5" aria-hidden />
            {t("custom.entity.manage")}
          </Link>
        )}
      </div>
      <div className="space-y-5">
        {sections.map((s, i) => {
          const shown = s.fields.map((k) => def.fields.find((f) => f.key === k)!).filter((f) => isVisible(f, data));
          if (shown.length === 0) return null;
          return (
            <section key={i}>
              {s.title && <h3 className="mb-2.5 text-[11.5px] font-semibold tracking-wide text-ink-subtle uppercase">{s.title}</h3>}
              <dl className={cn("grid gap-x-6 gap-y-3", s.columns === 2 && "sm:grid-cols-2")}>
                {shown.map((f) => (
                  <div key={f.key} className="min-w-0">
                    <dt className="text-[12px] text-ink-subtle">{f.label}</dt>
                    <dd className="mt-0.5 min-w-0 text-[13.5px] break-words">
                      <FieldValue field={f} value={data[f.key]} refs={record.custom_refs} />
                    </dd>
                  </div>
                ))}
              </dl>
            </section>
          );
        })}
      </div>
    </Card>
  );
}

/** Fields that can appear on list rows (no links: rows are links themselves). */
const LISTABLE = (f: CustomField) => f.field_type !== "relation" && f.field_type !== "textarea";

function storageKey(company: string, entity: EntityKey) {
  return `ledger.customColumns.${company}.${entity}`;
}

/**
 * Custom filters and list columns of a record list. Filters go to the API
 * as `custom`; the chosen columns are remembered on this device.
 */
export function useCustomListState(entity: EntityKey) {
  const { active } = useCompany();
  const def = useEntityFields(entity);
  const [filters, setFilters] = useState<Condition[]>([]);
  const [shown, setShownState] = useState<string[]>([]);
  const company = active?.company_id;
  useEffect(() => {
    if (!company) return;
    try {
      const raw = localStorage.getItem(storageKey(company, entity));
      const list = raw ? (JSON.parse(raw) as unknown) : [];
      setShownState(Array.isArray(list) ? list.filter((x): x is string => typeof x === "string") : []);
    } catch {
      setShownState([]);
    }
  }, [company, entity]);
  const setShown = useCallback(
    (keys: string[]) => {
      setShownState(keys);
      if (company) localStorage.setItem(storageKey(company, entity), JSON.stringify(keys));
    },
    [company, entity],
  );
  const columns = useMemo(() => (def?.fields ?? []).filter((f) => LISTABLE(f) && shown.includes(f.key)), [def, shown]);
  const param = filters.length ? JSON.stringify(filters) : undefined;
  return { def, filters, setFilters, shown, setShown, columns, param };
}

/** "Custom fields" button opening the filter and column editor, plus the active filter chips. */
export function CustomListControls({ state, members, onChange }: { state: ReturnType<typeof useCustomListState>; members: Member[]; onChange?: () => void }) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const fields = useMemo(() => state.def?.fields ?? [], [state.def]);
  const columns = useColumns(fields, false);
  const nameOf = (id: unknown) => members.find((m) => m.user_id === id)?.display_name || members.find((m) => m.user_id === id)?.full_name || String(id);
  if (fields.length === 0) return null;
  const describe = (c: Condition) => {
    const col = columns.find((x) => x.key === c.field);
    let v = "";
    if (needsValue(c.op)) {
      const vals = Array.isArray(c.value) ? c.value : [c.value];
      v = vals
        .map((x) => {
          const choice = col?.field?.options.choices?.find((ch) => ch.value === x);
          if (choice) return choice.label;
          if (col?.kind === "boolean") return x ? t("custom.value.yes") : t("custom.value.no");
          if (col?.kind === "user") return nameOf(x);
          return String(x);
        })
        .join(", ");
    }
    return `${col?.label ?? c.field} ${t(`custom.op.${c.op}` as MessageKey)}${v ? ` ${v}` : ""}`;
  };
  const count = state.filters.length;
  return (
    <>
      <Button size="sm" variant={count ? "secondary" : "ghost"} onClick={() => setOpen(true)} className="h-8">
        <SlidersHorizontal className="size-3.5" aria-hidden />
        {t("custom.entity.filterButton")}
        {count > 0 && <span className="rounded-full bg-accent px-1.5 text-[11px] font-semibold text-white">{count}</span>}
      </Button>
      {count > 0 && (
        <div className="col-span-2 flex flex-wrap gap-1.5 sm:basis-full">
          {state.filters.map((f, i) => (
            <span key={i} className="inline-flex h-7 items-center gap-1 rounded-full border border-border bg-surface-raised pr-1 pl-3 text-[12.5px]">
              {describe(f)}
              <button
                type="button"
                className="grid size-5 place-items-center rounded-full text-ink-subtle hover:bg-surface-sunken hover:text-ink"
                aria-label={t("custom.view.removeFilter", { filter: describe(f) })}
                onClick={() => {
                  state.setFilters(state.filters.filter((_, j) => j !== i));
                  onChange?.();
                }}
              >
                <X className="size-3" aria-hidden />
              </button>
            </span>
          ))}
        </div>
      )}
      <CustomListDialog
        open={open}
        onClose={() => setOpen(false)}
        state={state}
        columns={columns}
        members={members}
        onApply={() => {
          setOpen(false);
          onChange?.();
        }}
      />
    </>
  );
}

function CustomListDialog({
  open,
  onClose,
  state,
  columns,
  members,
  onApply,
}: {
  open: boolean;
  onClose: () => void;
  state: ReturnType<typeof useCustomListState>;
  columns: ReturnType<typeof useColumns>;
  members: Member[];
  onApply: () => void;
}) {
  const { t } = useI18n();
  const [draft, setDraft] = useState<Condition[]>([]);
  const [shown, setShown] = useState<string[]>([]);
  const [wasOpen, setWasOpen] = useState(false);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) {
      setDraft(state.filters);
      setShown(state.shown);
    }
  }
  const fields = state.def?.fields ?? [];
  const first = columns[0];
  const apply = () => {
    state.setFilters(draft.filter((c) => !needsValue(c.op) || (c.value !== null && c.value !== "" && !(Array.isArray(c.value) && c.value.length === 0))));
    state.setShown(shown);
    onApply();
  };
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={t("custom.entity.filterTitle")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={apply}>
            {t("custom.entity.apply")}
          </Button>
        </>
      }
    >
      <div className="space-y-6">
        <section>
          <h3 className="mb-2 text-[13px] font-semibold">{t("custom.view.filters")}</h3>
          {draft.length === 0 && <p className="mb-2 text-[13px] text-ink-muted">{t("custom.entity.noFilters")}</p>}
          <ul className="space-y-2">
            {draft.map((c, i) => (
              <ConditionRow key={i} c={c} columns={columns} members={members} onChange={(n) => setDraft((d) => d.map((x, j) => (j === i ? n : x)))} onRemove={() => setDraft((d) => d.filter((_, j) => j !== i))} />
            ))}
          </ul>
          {first && draft.length < 20 && (
            <Button size="sm" variant="ghost" className="mt-2" onClick={() => setDraft((d) => [...d, { field: first.key, op: opsForKind(first.kind)[0] ?? "eq", value: null }])}>
              <Plus className="size-3.5" aria-hidden />
              {t("custom.view.addFilter")}
            </Button>
          )}
        </section>
        <section>
          <h3 className="mb-1 text-[13px] font-semibold">{t("custom.entity.showOnList")}</h3>
          <p className="mb-2.5 text-[12.5px] text-ink-muted">{t("custom.entity.showOnListHint")}</p>
          <div className="flex flex-wrap gap-1.5" role="group" aria-label={t("custom.entity.showOnList")}>
            {fields.filter(LISTABLE).map((f) => {
              const on = shown.includes(f.key);
              return (
                <button
                  key={f.key}
                  type="button"
                  aria-pressed={on}
                  onClick={() => setShown((s) => (on ? s.filter((k) => k !== f.key) : [...s, f.key].slice(0, 4)))}
                  className={cn("h-7 rounded-full border px-2.5 text-[12.5px]", on ? "border-accent bg-accent-soft text-accent" : "border-border text-ink-muted hover:text-ink")}
                >
                  {f.label}
                </button>
              );
            })}
          </div>
        </section>
      </div>
    </Dialog>
  );
}

/** The chosen custom values on a list row, as compact "Label value" pairs. */
export function CustomRowValues({ columns, data, members, className }: { columns: CustomField[]; data: RecordData; members: Member[]; className?: string }) {
  const refs = useMemo(() => {
    const out: Record<string, RefLabel> = {};
    for (const m of members) out[m.user_id] = { kind: "user", label: m.display_name || m.full_name };
    return out;
  }, [members]);
  const shown = columns.filter((f) => data[f.key] !== undefined && data[f.key] !== null && data[f.key] !== "");
  if (shown.length === 0) return null;
  return (
    <div className={cn("flex min-w-0 flex-wrap gap-x-3 gap-y-1 text-[12px] text-ink-muted", className)}>
      {shown.map((f) => (
        <span key={f.key} className="inline-flex min-w-0 items-center gap-1">
          <span className="text-ink-subtle">{f.label}</span>
          <span className="min-w-0 truncate text-ink">
            <FieldValue field={f} value={data[f.key]} refs={refs} compact plain />
          </span>
        </span>
      ))}
    </div>
  );
}
