"use client";

import { useEffect, useState } from "react";

import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { ModuleDetail } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { MODULE_COLORS, MODULE_ICONS, slugKey } from "@/lib/custom";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";

import { moduleIcons } from "./module-icon";

const TITLE_TYPES = ["text", "email", "phone", "url", "select", "number", "date", "formula", "currency"];

type Form = {
  name: string;
  plural_name: string;
  key: string;
  keyTouched: boolean;
  number_prefix: string;
  description: string;
  icon: string;
  color: string;
  title_field_key: string;
  is_active: boolean;
};

function initial(m: ModuleDetail | null): Form {
  return {
    name: m?.name ?? "",
    plural_name: m?.plural_name ?? "",
    key: m?.key ?? "",
    keyTouched: !!m,
    number_prefix: m?.number_prefix ?? "",
    description: m?.description ?? "",
    icon: m?.icon ?? "box",
    color: m?.color ?? "#0f766e",
    title_field_key: m?.title_field_key ?? "",
    is_active: m?.is_active ?? true,
  };
}

/** Create a module, or change its name, look, numbering, title and status. */
export function ModuleSheet({ open, module, onClose, onSaved }: { open: boolean; module: ModuleDetail | null; onClose: () => void; onSaved: (m: ModuleDetail) => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [form, setForm] = useState<Form>(() => initial(module));
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (open) {
      setForm(initial(module));
      setErrors({ fields: {} });
    }
  }, [open, module]);
  const set = <K extends keyof Form>(k: K, v: Form[K]) => setForm((p) => ({ ...p, [k]: v }));
  const err = (k: string, label: string) => fieldMessage(label, errors.fields[k]);

  const save = async (e?: React.FormEvent) => {
    e?.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const body = {
        name: form.name,
        plural_name: form.plural_name,
        number_prefix: form.number_prefix.trim() || undefined,
        description: form.description.trim() || null,
        icon: form.icon,
        color: form.color,
      };
      const m = module
        ? await api<ModuleDetail>(`/api/v1/custom/modules/${module.id}`, {
            method: "PATCH",
            body: { ...body, version: module.version, title_field_key: form.title_field_key || null, is_active: form.is_active },
          })
        : await api<ModuleDetail>("/api/v1/custom/modules", { method: "POST", body: { ...body, key: form.keyTouched ? form.key : undefined, description: body.description ?? undefined } });
      onSaved(m);
      onClose();
    } catch (er) {
      setErrors(toFormErrors(er));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={onClose}
      side
      title={module ? t("custom.module.settings") : t("custom.module.new")}
      description={module ? undefined : t("custom.module.newHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={() => void save()} loading={busy}>
            {module ? t("common.save") : t("custom.module.create")}
          </Button>
        </>
      }
    >
      <form onSubmit={save} noValidate className="space-y-4">
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("custom.module.name")} htmlFor="ms-name" error={err("name", t("custom.module.name"))} hint={t("custom.module.nameHint")}>
            <Input id="ms-name" autoFocus value={form.name} maxLength={60} invalid={!!errors.fields.name} onChange={(e) => set("name", e.target.value)} />
          </Field>
          <Field label={t("custom.module.plural")} htmlFor="ms-plural" error={err("plural_name", t("custom.module.plural"))} hint={t("custom.module.pluralHint")}>
            <Input
              id="ms-plural"
              value={form.plural_name}
              maxLength={60}
              invalid={!!errors.fields.plural_name}
              onChange={(e) => {
                const v = e.target.value;
                setForm((p) => ({ ...p, plural_name: v, key: p.keyTouched ? p.key : slugKey(v) }));
              }}
            />
          </Field>
          <Field label={t("custom.module.key")} htmlFor="ms-key" error={err("key", t("custom.module.key"))} hint={module ? t("custom.field.keyFixed") : t("custom.module.keyHint")}>
            <Input
              id="ms-key"
              value={form.key}
              disabled={!!module}
              className="font-mono text-[13px]"
              invalid={!!errors.fields.key}
              onChange={(e) => setForm((p) => ({ ...p, key: e.target.value.toLowerCase().replace(/[^a-z0-9_]/g, ""), keyTouched: true }))}
            />
          </Field>
          <Field label={t("custom.module.prefix")} htmlFor="ms-prefix" error={err("number_prefix", t("custom.module.prefix"))} hint={t("custom.module.prefixHint", { example: `${form.number_prefix || "REC"}-0001` })}>
            <Input id="ms-prefix" value={form.number_prefix} maxLength={8} className="font-mono uppercase" invalid={!!errors.fields.number_prefix} onChange={(e) => set("number_prefix", e.target.value.toUpperCase().replace(/[^A-Z0-9]/g, ""))} />
          </Field>
        </div>
        <Field label={t("custom.module.description")} htmlFor="ms-desc" error={err("description", t("custom.module.description"))}>
          <Input id="ms-desc" value={form.description} maxLength={500} onChange={(e) => set("description", e.target.value)} />
        </Field>
        <div>
          <p className="mb-2 text-[13px] font-medium">{t("custom.module.icon")}</p>
          <div role="radiogroup" aria-label={t("custom.module.icon")} className="grid grid-cols-8 gap-1.5">
            {MODULE_ICONS.map((i) => {
              const Icon = moduleIcons[i]!;
              const on = form.icon === i;
              return (
                <button
                  key={i}
                  type="button"
                  role="radio"
                  aria-checked={on}
                  aria-label={i}
                  onClick={() => set("icon", i)}
                  className={cn("grid aspect-square place-items-center rounded-md border transition-colors", on ? "border-transparent text-white" : "border-border text-ink-muted hover:border-border-strong hover:text-ink")}
                  style={on ? { backgroundColor: form.color } : undefined}
                >
                  <Icon className="size-4" aria-hidden />
                </button>
              );
            })}
          </div>
        </div>
        <div>
          <p className="mb-2 text-[13px] font-medium">{t("custom.module.color")}</p>
          <div role="radiogroup" aria-label={t("custom.module.color")} className="flex flex-wrap gap-2">
            {MODULE_COLORS.map((c) => (
              <button
                key={c}
                type="button"
                role="radio"
                aria-checked={form.color === c}
                aria-label={c}
                onClick={() => set("color", c)}
                className={cn("size-7 rounded-full ring-offset-2 ring-offset-surface-raised transition-shadow", form.color === c && "ring-2 ring-ink")}
                style={{ backgroundColor: c }}
              />
            ))}
          </div>
        </div>
        {module && (
          <>
            <Field label={t("custom.module.titleField")} htmlFor="ms-title" error={err("title_field_key", t("custom.module.titleField"))} hint={t("custom.module.titleFieldHint")}>
              <Select id="ms-title" value={form.title_field_key} onChange={(e) => set("title_field_key", e.target.value)}>
                <option value="">{t("custom.module.titleNumber")}</option>
                {module.fields
                  .filter((f) => !f.archived_at && TITLE_TYPES.includes(f.field_type))
                  .map((f) => (
                    <option key={f.key} value={f.key}>
                      {f.label}
                    </option>
                  ))}
              </Select>
            </Field>
            <label className="flex items-start gap-2.5 text-[13.5px]">
              <input type="checkbox" className="mt-0.5 size-4 accent-[var(--accent)]" checked={form.is_active} onChange={(e) => set("is_active", e.target.checked)} />
              <span>
                {t("custom.module.active")}
                <span className="block text-[12px] text-ink-subtle">{t("custom.module.activeHint")}</span>
              </span>
            </label>
          </>
        )}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
