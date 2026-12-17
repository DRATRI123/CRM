"use client";

import { useCallback, useMemo, useState, type FormEvent } from "react";
import { Clock3, Pencil, Plus, Star, Trash2, Users } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import type { Shift } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { weekdayNames } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

type Form = { name: string; start_time: string; end_time: string; grace_minutes: string; weekly_off: number[]; is_default: boolean };

function ShiftDialog({ value, open, onClose, onSaved }: { value: Shift | null; open: boolean; onClose: () => void; onSaved: () => void }) {
  const { t, locale } = useI18n();
  const { api } = useCompany();
  const days = useMemo(() => weekdayNames(locale), [locale]);
  const [form, setForm] = useState<Form>({ name: "", start_time: "09:30", end_time: "18:30", grace_minutes: "10", weekly_off: [0], is_default: false });
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [key, setKey] = useState<string>();
  const k = open ? (value?.id ?? "new") : undefined;
  if (k !== key) {
    setKey(k);
    setErrors({ fields: {} });
    setForm(
      value
        ? { name: value.name, start_time: value.start_time, end_time: value.end_time, grace_minutes: String(value.grace_minutes), weekly_off: value.weekly_off, is_default: value.is_default }
        : { name: "", start_time: "09:30", end_time: "18:30", grace_minutes: "10", weekly_off: [0], is_default: false },
    );
  }
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    const body = { ...form, grace_minutes: Number(form.grace_minutes) || 0 };
    try {
      if (value) await api(`/api/v1/shifts/${value.id}`, { method: "PATCH", body: { ...body, version: value.version, is_default: form.is_default || undefined } });
      else await api("/api/v1/shifts", { method: "POST", body });
      onSaved();
      onClose();
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };
  const toggleDay = (d: number) =>
    setForm((x) => ({ ...x, weekly_off: x.weekly_off.includes(d) ? x.weekly_off.filter((y) => y !== d) : [...x.weekly_off, d].sort() }));
  const f = (k: string, label: string) => fieldMessage(label, errors.fields[k]);
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={value ? t("shifts.edit") : t("shifts.add")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="shift-form" variant="primary" loading={busy}>
            {t("common.save")}
          </Button>
        </>
      }
    >
      <form id="shift-form" onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-3">
        {errors.form && (
          <div className="sm:col-span-3">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        <Field label={t("org.field.name")} htmlFor="s-name" className="sm:col-span-3" error={f("name", t("org.field.name"))}>
          <Input id="s-name" value={form.name} onChange={(e) => setForm((x) => ({ ...x, name: e.target.value }))} autoFocus />
        </Field>
        <Field label={t("shifts.start")} htmlFor="s-start" error={f("start_time", t("shifts.start"))}>
          <Input id="s-start" type="time" value={form.start_time} onChange={(e) => setForm((x) => ({ ...x, start_time: e.target.value }))} />
        </Field>
        <Field label={t("shifts.end")} htmlFor="s-end" error={f("end_time", t("shifts.end"))}>
          <Input id="s-end" type="time" value={form.end_time} onChange={(e) => setForm((x) => ({ ...x, end_time: e.target.value }))} />
        </Field>
        <Field label={t("shifts.grace")} htmlFor="s-grace" error={f("grace_minutes", t("shifts.grace"))}>
          <Input id="s-grace" type="number" min={0} max={240} value={form.grace_minutes} onChange={(e) => setForm((x) => ({ ...x, grace_minutes: e.target.value }))} />
        </Field>
        <fieldset className="sm:col-span-3">
          <legend className="mb-1.5 text-[13px] font-medium">{t("shifts.daysOff")}</legend>
          <div className="flex flex-wrap gap-1.5">
            {days.map((d, i) => (
              <button
                key={i}
                type="button"
                aria-pressed={form.weekly_off.includes(i)}
                onClick={() => toggleDay(i)}
                className={cn(
                  "h-8 min-w-12 rounded-md border px-2.5 text-[13px] transition-colors",
                  form.weekly_off.includes(i) ? "border-accent bg-accent-soft font-medium text-accent" : "border-border text-ink-muted hover:border-border-strong",
                )}
              >
                {d}
              </button>
            ))}
          </div>
          {errors.fields.weekly_off && <p className="mt-1.5 text-[12.5px] text-danger">{fieldMessage(t("shifts.daysOff"), errors.fields.weekly_off)}</p>}
        </fieldset>
        {!value?.is_default && (
          <label className="flex items-center gap-2.5 text-[13px] sm:col-span-3">
            <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={form.is_default} onChange={(e) => setForm((x) => ({ ...x, is_default: e.target.checked }))} />
            {t("shifts.makeDefault")}
          </label>
        )}
      </form>
    </Dialog>
  );
}

export default function ShiftsPage() {
  const { t, locale } = useI18n();
  const { api, active, can } = useCompany();
  const days = useMemo(() => weekdayNames(locale), [locale]);
  const canManage = can("hr.shifts.manage");
  const fetcher = useCallback(() => api<Shift[]>("/api/v1/shifts"), [api]);
  const { data, loading, error, reload } = useResource(active ? fetcher : null);
  const [edit, setEdit] = useState<{ value: Shift | null } | null>(null);
  const [deleting, setDeleting] = useState<Shift | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();

  const remove = async () => {
    if (!deleting) return;
    setBusy(true);
    setErr(undefined);
    try {
      await api(`/api/v1/shifts/${deleting.id}`, { method: "DELETE" });
      setDeleting(null);
      await reload();
    } catch (e) {
      setErr(toFormErrors(e).form);
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <PageHeader
        title={t("nav.shifts")}
        description={t("shifts.subtitle")}
        actions={
          canManage && (
            <Button variant="primary" onClick={() => setEdit({ value: null })}>
              <Plus className="size-4" aria-hidden />
              {t("shifts.add")}
            </Button>
          )
        }
      />
      {error ? (
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      ) : loading && !data ? (
        <Card>
          <SkeletonRows rows={2} />
        </Card>
      ) : !data?.length ? (
        <Card>
          <EmptyState icon={Clock3} title={t("shifts.empty")} />
        </Card>
      ) : (
        <div className="grid gap-4 md:grid-cols-2 xl:grid-cols-3">
          {data.map((s) => (
            <Card key={s.id} className="group flex flex-col p-5">
              <div className="flex items-start justify-between gap-3">
                <div className="flex items-center gap-2">
                  <h2 className="text-[15px] font-semibold">{s.name}</h2>
                  {s.is_default && (
                    <Badge tone="accent">
                      <Star className="size-3" aria-hidden />
                      {t("shifts.default")}
                    </Badge>
                  )}
                </div>
                {canManage && (
                  <div className="-mt-1 -mr-2 flex opacity-100 sm:opacity-0 sm:group-focus-within:opacity-100 sm:group-hover:opacity-100">
                    <Button variant="ghost" size="icon" onClick={() => setEdit({ value: s })} aria-label={t("common.editItem", { name: s.name })}>
                      <Pencil className="size-4" />
                    </Button>
                    {!s.is_default && (
                      <Button variant="ghost" size="icon" onClick={() => setDeleting(s)} aria-label={t("common.deleteItem", { name: s.name })}>
                        <Trash2 className="size-4" />
                      </Button>
                    )}
                  </div>
                )}
              </div>
              <div className="mt-3 font-mono text-[22px] font-medium tabular-nums">
                {s.start_time}
                <span className="mx-1.5 text-ink-subtle">–</span>
                {s.end_time}
              </div>
              <div className="mt-1 text-[12.5px] text-ink-muted">{t("shifts.graceLine", { count: s.grace_minutes })}</div>
              <div className="mt-4 flex gap-1" aria-label={t("shifts.daysOff")}>
                {days.map((d, i) => (
                  <span
                    key={i}
                    className={cn(
                      "grid h-7 flex-1 place-items-center rounded text-[11px]",
                      s.weekly_off.includes(i) ? "bg-surface-sunken text-ink-subtle line-through" : "bg-accent-soft font-medium text-accent",
                    )}
                    title={s.weekly_off.includes(i) ? t("shifts.off") : t("shifts.working")}
                  >
                    {d.slice(0, 2)}
                  </span>
                ))}
              </div>
              <div className="mt-4 flex items-center gap-1.5 border-t border-border pt-3 text-[12.5px] text-ink-muted">
                <Users className="size-3.5" aria-hidden />
                {s.is_default ? t("shifts.defaultMembers", { count: s.member_count }) : t("shifts.members", { count: s.member_count })}
              </div>
            </Card>
          ))}
        </div>
      )}
      <ShiftDialog open={!!edit} value={edit?.value ?? null} onClose={() => setEdit(null)} onSaved={() => void reload()} />
      <ConfirmDialog
        open={!!deleting}
        onClose={() => setDeleting(null)}
        onConfirm={() => void remove()}
        title={t("shifts.deleteTitle", { name: deleting?.name ?? "" })}
        description={t("shifts.deleteBody")}
        confirmLabel={t("common.delete")}
        busy={busy}
        error={err}
      />
    </>
  );
}
