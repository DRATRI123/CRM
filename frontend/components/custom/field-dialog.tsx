"use client";

import { useEffect, useMemo, useState } from "react";
import {
  AlignLeft,
  AtSign,
  Calculator,
  Calendar,
  CalendarClock,
  CheckSquare,
  CircleDot,
  Hash,
  IndianRupee,
  Link2,
  ListChecks,
  Percent,
  Phone,
  Plus,
  Trash2,
  Type,
  UserRound,
  Waypoints,
  type LucideIcon,
} from "lucide-react";

import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { Choice, Condition, ConditionOp, CustomField, CustomModule, FieldOptions, FieldType, ModuleDetail } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { checkFormula, FIELD_TYPES, isNumeric, needsValue, NO_UNIQUE, opsFor, slugKey } from "@/lib/custom";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n, type MessageKey } from "@/lib/i18n";

export const fieldTypeIcon: Record<FieldType, LucideIcon> = {
  text: Type,
  textarea: AlignLeft,
  number: Hash,
  currency: IndianRupee,
  percent: Percent,
  date: Calendar,
  datetime: CalendarClock,
  boolean: CheckSquare,
  select: CircleDot,
  multi_select: ListChecks,
  email: AtSign,
  phone: Phone,
  url: Link2,
  user: UserRound,
  relation: Waypoints,
  formula: Calculator,
};

const CHOICE_COLORS = ["#15803d", "#0e7490", "#1d4ed8", "#7c3aed", "#be123c", "#c2410c", "#b45309", "#475569"];

type Form = {
  label: string;
  key: string;
  keyTouched: boolean;
  field_type: FieldType;
  required: boolean;
  is_unique: boolean;
  help_text: string;
  choices: Choice[];
  decimals: string;
  currency: string;
  min: string;
  max: string;
  max_length: string;
  formula: string;
  target: "customer" | "module";
  module_id: string;
  visible: boolean;
  vis_field: string;
  vis_op: ConditionOp;
  vis_value: string;
};

function initial(f: CustomField | null): Form {
  const o = f?.options ?? {};
  const v = o.visible_if;
  return {
    label: f?.label ?? "",
    key: f?.key ?? "",
    keyTouched: !!f,
    field_type: f?.field_type ?? "text",
    required: f?.required ?? false,
    is_unique: f?.is_unique ?? false,
    help_text: f?.help_text ?? "",
    choices: o.choices ?? [
      { value: "", label: "" },
      { value: "", label: "" },
    ],
    decimals: o.decimals !== undefined ? String(o.decimals) : "",
    currency: o.currency ?? "",
    min: o.min !== undefined ? String(o.min) : "",
    max: o.max !== undefined ? String(o.max) : "",
    max_length: o.max_length !== undefined ? String(o.max_length) : "",
    formula: o.formula ?? "",
    target: o.target ?? "module",
    module_id: o.module_id ?? "",
    visible: !!v,
    vis_field: v?.field ?? "",
    vis_op: v?.op ?? "eq",
    vis_value: v?.value === undefined || v?.value === null ? "" : String(v.value),
  };
}

function options(f: Form, others: CustomField[]): FieldOptions {
  const o: FieldOptions = {};
  const num = (s: string) => (s.trim() === "" ? undefined : Number(s));
  const t = f.field_type;
  if (t === "select" || t === "multi_select") o.choices = f.choices.filter((c) => c.label.trim() !== "");
  if (t === "text" || t === "textarea") o.max_length = num(f.max_length);
  if (t === "number" || t === "percent" || t === "formula") o.decimals = num(f.decimals);
  if (t === "currency" && f.currency.trim()) o.currency = f.currency.trim().toUpperCase();
  if (t === "number" || t === "currency" || t === "percent") {
    o.min = num(f.min);
    o.max = num(f.max);
  }
  if (t === "formula") o.formula = f.formula.trim();
  if (t === "relation") {
    o.target = f.target;
    if (f.target === "module") o.module_id = f.module_id || undefined;
  }
  if (f.visible && f.vis_field) {
    const ctrl = others.find((x) => x.key === f.vis_field);
    let value: unknown = f.vis_value;
    if (ctrl?.field_type === "boolean") value = (f.vis_value || "true") === "true";
    else if (ctrl && isNumeric(ctrl.field_type) && f.vis_value.trim() !== "") value = Number(f.vis_value);
    o.visible_if = { field: f.vis_field, op: f.vis_op, value: needsValue(f.vis_op) ? value : null } as Condition;
  }
  return o;
}

/** Add or change one field of a module. */
export function FieldDialog({
  open,
  module,
  field,
  modules,
  onClose,
  onSaved,
}: {
  open: boolean;
  module: ModuleDetail;
  field: CustomField | null;
  modules: CustomModule[];
  onClose: () => void;
  onSaved: (m: ModuleDetail) => void;
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [form, setForm] = useState<Form>(() => initial(field));
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (open) {
      setForm(initial(field));
      setErrors({ fields: {} });
    }
  }, [open, field]);
  const set = <K extends keyof Form>(k: K, v: Form[K]) => setForm((p) => ({ ...p, [k]: v }));
  const others = useMemo(() => module.fields.filter((f) => !f.archived_at && f.id !== field?.id), [module.fields, field]);
  const t_ = form.field_type;
  const formulaProblem = t_ === "formula" && form.formula.trim() ? checkFormula(form.formula, module.fields, form.key || "__new") : null;
  const err = (k: string, label: string) => fieldMessage(label, errors.fields[k]);
  const ctrl = others.find((x) => x.key === form.vis_field);

  const save = async (e?: React.FormEvent) => {
    e?.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const opts = options(form, others);
      const m = field
        ? await api<ModuleDetail>(`/api/v1/custom/fields/${field.id}`, {
            method: "PATCH",
            body: { version: field.version, label: form.label, required: form.required, is_unique: form.is_unique, help_text: form.help_text.trim() || null, options: opts },
          })
        : await api<ModuleDetail>(`/api/v1/custom/modules/${module.key}/fields`, {
            method: "POST",
            body: {
              label: form.label,
              key: form.keyTouched ? form.key : undefined,
              field_type: form.field_type,
              required: form.required,
              is_unique: form.is_unique,
              help_text: form.help_text.trim() || undefined,
              options: opts,
            },
          });
      onSaved(m);
      onClose();
    } catch (er) {
      setErrors(toFormErrors(er));
    } finally {
      setBusy(false);
    }
  };

  const insert = (key: string) => set("formula", `${form.formula}${form.formula && !/[\s(,]$/.test(form.formula) ? " " : ""}${key}`);

  return (
    <Dialog
      open={open}
      onClose={onClose}
      side
      title={field ? t("custom.field.edit", { label: field.label }) : t("custom.field.add")}
      description={field ? t(`custom.type.${field.field_type}` as MessageKey) : t("custom.field.addHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={() => void save()} loading={busy} disabled={!!formulaProblem}>
            {field ? t("common.save") : t("custom.field.addButton")}
          </Button>
        </>
      }
    >
      <form onSubmit={save} noValidate className="space-y-5">
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        {!field && (
          <div>
            <p className="mb-2 text-[13px] font-medium">{t("custom.field.type")}</p>
            <div role="radiogroup" aria-label={t("custom.field.type")} className="grid grid-cols-2 gap-1.5 sm:grid-cols-4">
              {FIELD_TYPES.map((ft) => {
                const Icon = fieldTypeIcon[ft];
                const on = ft === form.field_type;
                return (
                  <button
                    key={ft}
                    type="button"
                    role="radio"
                    aria-checked={on}
                    onClick={() => set("field_type", ft)}
                    className={cn(
                      "flex h-16 flex-col items-center justify-center gap-1 rounded-md border text-[12px] transition-colors",
                      on ? "border-accent bg-accent-soft font-medium text-accent" : "border-border bg-surface-raised text-ink-muted hover:border-border-strong hover:text-ink",
                    )}
                  >
                    <Icon className="size-4" aria-hidden />
                    {t(`custom.type.${ft}` as MessageKey)}
                  </button>
                );
              })}
            </div>
            {errors.fields.field_type && <p className="mt-1.5 text-[12.5px] text-danger">{err("field_type", t("custom.field.type"))}</p>}
          </div>
        )}
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("custom.field.label")} htmlFor="fd-label" error={err("label", t("custom.field.label"))}>
            <Input
              id="fd-label"
              value={form.label}
              maxLength={80}
              autoFocus
              invalid={!!errors.fields.label}
              onChange={(e) => {
                const label = e.target.value;
                setForm((p) => ({ ...p, label, key: p.keyTouched ? p.key : slugKey(label, 36) }));
              }}
            />
          </Field>
          <Field label={t("custom.field.key")} htmlFor="fd-key" error={err("key", t("custom.field.key"))} hint={field ? t("custom.field.keyFixed") : t("custom.field.keyHint")}>
            <Input
              id="fd-key"
              value={form.key}
              disabled={!!field}
              className="font-mono text-[13px]"
              invalid={!!errors.fields.key}
              onChange={(e) => setForm((p) => ({ ...p, key: e.target.value.toLowerCase().replace(/[^a-z0-9_]/g, ""), keyTouched: true }))}
            />
          </Field>
        </div>

        {(t_ === "select" || t_ === "multi_select") && (
          <div>
            <p className="mb-2 text-[13px] font-medium">{t("custom.field.choices")}</p>
            <ul className="space-y-1.5">
              {form.choices.map((c, i) => (
                <li key={i} className="flex items-center gap-2">
                  <button
                    type="button"
                    className="size-6 shrink-0 rounded-full border border-border"
                    style={{ backgroundColor: c.color ?? "transparent" }}
                    aria-label={t("custom.field.choiceColor", { label: c.label || String(i + 1) })}
                    onClick={() => {
                      const idx = c.color ? CHOICE_COLORS.indexOf(c.color) : -1;
                      const next = idx === CHOICE_COLORS.length - 1 ? undefined : CHOICE_COLORS[idx + 1];
                      set("choices", form.choices.map((x, j) => (j === i ? { ...x, color: next } : x)));
                    }}
                  />
                  <Input
                    aria-label={t("custom.field.choiceLabel", { n: i + 1 })}
                    value={c.label}
                    maxLength={60}
                    onChange={(e) => set("choices", form.choices.map((x, j) => (j === i ? { ...x, label: e.target.value } : x)))}
                  />
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    aria-label={t("custom.field.removeChoice")}
                    disabled={form.choices.length <= 1}
                    onClick={() => set("choices", form.choices.filter((_, j) => j !== i))}
                  >
                    <Trash2 className="size-4" aria-hidden />
                  </Button>
                </li>
              ))}
            </ul>
            <Button type="button" variant="ghost" size="sm" className="mt-1.5" onClick={() => set("choices", [...form.choices, { value: "", label: "" }])} disabled={form.choices.length >= 100}>
              <Plus className="size-3.5" aria-hidden />
              {t("custom.field.addChoice")}
            </Button>
            {errors.fields["options.choices"] && <p className="mt-1 text-[12.5px] text-danger">{err("options.choices", t("custom.field.choices"))}</p>}
            {field && <p className="mt-1 text-[12px] text-ink-subtle">{t("custom.field.choicesHint")}</p>}
          </div>
        )}

        {t_ === "formula" && (
          <div>
            <Field label={t("custom.field.formula")} htmlFor="fd-formula" error={formulaProblem ? `${t("custom.field.formula")} ${formulaProblem}` : err("options.formula", t("custom.field.formula"))} hint={t("custom.field.formulaHint")}>
              <textarea
                id="fd-formula"
                rows={3}
                value={form.formula}
                spellCheck={false}
                onChange={(e) => set("formula", e.target.value)}
                aria-invalid={!!formulaProblem || undefined}
                className="w-full resize-y rounded-md border border-border bg-surface-raised px-3 py-2 font-mono text-[13px] leading-6 outline-none focus:border-accent focus:ring-2 focus:ring-accent/20 aria-[invalid]:border-danger"
                placeholder="qty * rate"
              />
            </Field>
            <div className="mt-2 flex flex-wrap gap-1">
              {others
                .filter((f) => isNumeric(f.field_type) || f.field_type === "date" || f.field_type === "datetime")
                .map((f) => (
                  <button key={f.key} type="button" onClick={() => insert(f.key)} className="rounded border border-border bg-surface-sunken px-1.5 py-0.5 font-mono text-[11.5px] text-ink-muted hover:text-ink" title={f.label}>
                    {f.key}
                  </button>
                ))}
              {["round(", "min(", "max(", "abs(", "days("].map((fn) => (
                <button key={fn} type="button" onClick={() => insert(fn)} className="rounded border border-dashed border-border px-1.5 py-0.5 font-mono text-[11.5px] text-ink-subtle hover:text-ink">
                  {fn})
                </button>
              ))}
            </div>
          </div>
        )}

        {(t_ === "number" || t_ === "percent" || t_ === "formula" || t_ === "currency") && (
          <div className="grid gap-4 sm:grid-cols-3">
            {t_ !== "currency" ? (
              <Field label={t("custom.field.decimals")} htmlFor="fd-dec" error={err("options.decimals", t("custom.field.decimals"))}>
                <Select id="fd-dec" value={form.decimals} onChange={(e) => set("decimals", e.target.value)}>
                  <option value="">{t("custom.field.decimalsDefault", { n: t_ === "number" ? 0 : 2 })}</option>
                  {[0, 1, 2, 3, 4, 5, 6].map((n) => (
                    <option key={n} value={n}>
                      {n}
                    </option>
                  ))}
                </Select>
              </Field>
            ) : (
              <Field label={t("custom.field.currency")} htmlFor="fd-cur" error={err("options.currency", t("custom.field.currency"))}>
                <Input id="fd-cur" value={form.currency} maxLength={3} placeholder="INR" className="font-mono uppercase" onChange={(e) => set("currency", e.target.value.toUpperCase())} />
              </Field>
            )}
            {t_ !== "formula" && (
              <>
                <Field label={t("custom.field.min")} htmlFor="fd-min" error={err("options.min", t("custom.field.min"))}>
                  <Input id="fd-min" inputMode="decimal" value={form.min} onChange={(e) => set("min", e.target.value)} />
                </Field>
                <Field label={t("custom.field.max")} htmlFor="fd-max" error={err("options.max", t("custom.field.max"))}>
                  <Input id="fd-max" inputMode="decimal" value={form.max} onChange={(e) => set("max", e.target.value)} />
                </Field>
              </>
            )}
          </div>
        )}

        {(t_ === "text" || t_ === "textarea") && (
          <Field label={t("custom.field.maxLength")} htmlFor="fd-len" error={err("options.max_length", t("custom.field.maxLength"))} hint={t("custom.field.maxLengthHint", { n: t_ === "text" ? 500 : 10000 })}>
            <Input id="fd-len" inputMode="numeric" value={form.max_length} onChange={(e) => set("max_length", e.target.value.replace(/\D/g, ""))} />
          </Field>
        )}

        {t_ === "relation" && (
          <div className="grid gap-4 sm:grid-cols-2">
            <Field label={t("custom.field.linksTo")} htmlFor="fd-target" error={err("options.target", t("custom.field.linksTo"))}>
              <Select id="fd-target" value={form.target} disabled={!!field} onChange={(e) => set("target", e.target.value as Form["target"])}>
                <option value="module">{t("custom.field.targetModule")}</option>
                <option value="customer">{t("custom.field.targetCustomer")}</option>
              </Select>
            </Field>
            {form.target === "module" && (
              <Field label={t("custom.field.module")} htmlFor="fd-mod" error={err("options.module_id", t("custom.field.module"))}>
                <Select id="fd-mod" value={form.module_id} disabled={!!field} invalid={!!errors.fields["options.module_id"]} onChange={(e) => set("module_id", e.target.value)}>
                  <option value="">{t("custom.value.choose")}</option>
                  {modules.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.plural_name}
                    </option>
                  ))}
                </Select>
              </Field>
            )}
          </div>
        )}

        <Field label={t("custom.field.help")} htmlFor="fd-help" error={err("help_text", t("custom.field.help"))}>
          <Input id="fd-help" value={form.help_text} maxLength={200} onChange={(e) => set("help_text", e.target.value)} />
        </Field>

        {t_ !== "formula" && (
          <div className="space-y-2.5">
            <label className="flex items-start gap-2.5 text-[13.5px]">
              <input type="checkbox" className="mt-0.5 size-4 accent-[var(--accent)]" checked={form.required} onChange={(e) => set("required", e.target.checked)} />
              <span>
                {t("custom.field.required")}
                <span className="block text-[12px] text-ink-subtle">{t_ === "boolean" ? t("custom.field.requiredTick") : t("custom.field.requiredHint")}</span>
              </span>
            </label>
            {!NO_UNIQUE.includes(t_) && (
              <label className="flex items-start gap-2.5 text-[13.5px]">
                <input type="checkbox" className="mt-0.5 size-4 accent-[var(--accent)]" checked={form.is_unique} onChange={(e) => set("is_unique", e.target.checked)} />
                <span>
                  {t("custom.field.unique")}
                  <span className="block text-[12px] text-ink-subtle">{t("custom.field.uniqueHint")}</span>
                </span>
              </label>
            )}
            {errors.fields.is_unique && <p className="text-[12.5px] text-danger">{err("is_unique", t("custom.field.unique"))}</p>}
          </div>
        )}

        {others.length > 0 && (
          <div className="rounded-lg border border-border p-3.5">
            <label className="flex items-center gap-2.5 text-[13.5px] font-medium">
              <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={form.visible} onChange={(e) => setForm((p) => ({ ...p, visible: e.target.checked, vis_field: p.vis_field || (others[0]?.key ?? "") }))} />
              {t("custom.field.conditional")}
            </label>
            {form.visible && (
              <div className="mt-3 grid gap-2 sm:grid-cols-3">
                <Select aria-label={t("custom.field.when")} value={form.vis_field} onChange={(e) => setForm((p) => ({ ...p, vis_field: e.target.value, vis_value: "", vis_op: "eq" }))}>
                  {others.map((f) => (
                    <option key={f.key} value={f.key}>
                      {f.label}
                    </option>
                  ))}
                </Select>
                <Select aria-label={t("custom.view.op")} value={form.vis_op} onChange={(e) => set("vis_op", e.target.value as ConditionOp)}>
                  {opsFor(ctrl?.field_type ?? "text")
                    .filter((o) => o !== "in")
                    .map((o) => (
                      <option key={o} value={o}>
                        {t(`custom.op.${o}` as MessageKey)}
                      </option>
                    ))}
                </Select>
                {needsValue(form.vis_op) &&
                  (ctrl?.field_type === "select" || ctrl?.field_type === "multi_select" ? (
                    <Select aria-label={t("custom.view.value")} value={form.vis_value} onChange={(e) => set("vis_value", e.target.value)}>
                      <option value="">{t("custom.value.choose")}</option>
                      {(ctrl.options.choices ?? []).map((c) => (
                        <option key={c.value} value={c.value}>
                          {c.label}
                        </option>
                      ))}
                    </Select>
                  ) : ctrl?.field_type === "boolean" ? (
                    <Select aria-label={t("custom.view.value")} value={form.vis_value || "true"} onChange={(e) => set("vis_value", e.target.value)}>
                      <option value="true">{t("custom.value.yes")}</option>
                      <option value="false">{t("custom.value.no")}</option>
                    </Select>
                  ) : (
                    <Input aria-label={t("custom.view.value")} value={form.vis_value} onChange={(e) => set("vis_value", e.target.value)} />
                  ))}
              </div>
            )}
            {errors.fields["options.visible_if"] && <p className="mt-2 text-[12.5px] text-danger">{err("options.visible_if", t("custom.field.conditional"))}</p>}
          </div>
        )}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
