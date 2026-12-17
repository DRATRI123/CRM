"use client";

import { useCallback, useMemo, useState, type FormEvent } from "react";
import { CalendarDays, ChevronLeft, ChevronRight, Plus, Trash2 } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { Branch, Holiday } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { formatDate, isoDate, parseDate } from "@/lib/hr";
import { intlLocale, useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

function AddHoliday({ open, year, branches, onClose, onSaved }: { open: boolean; year: number; branches: Branch[]; onClose: () => void; onSaved: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [form, setForm] = useState({ on_date: "", name: "", branch_id: "", is_optional: false });
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [wasOpen, setWasOpen] = useState(false);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) {
      const today = isoDate(new Date());
      setForm({ on_date: today.startsWith(String(year)) ? today : `${year}-01-01`, name: "", branch_id: "", is_optional: false });
      setErrors({ fields: {} });
    }
  }
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      await api("/api/v1/holidays", { method: "POST", body: { ...form, branch_id: form.branch_id || null } });
      onSaved();
      onClose();
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };
  const f = (k: string, label: string) => fieldMessage(label, errors.fields[k]);
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={t("holidays.add")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="hol-form" variant="primary" loading={busy}>
            {t("holidays.add")}
          </Button>
        </>
      }
    >
      <form id="hol-form" onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-2">
        {errors.form && (
          <div className="sm:col-span-2">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        <Field label={t("org.field.name")} htmlFor="h-name" className="sm:col-span-2" error={f("name", t("org.field.name"))}>
          <Input id="h-name" value={form.name} onChange={(e) => setForm((x) => ({ ...x, name: e.target.value }))} placeholder={t("holidays.namePlaceholder")} autoFocus />
        </Field>
        <Field label={t("attendance.date")} htmlFor="h-date" error={f("on_date", t("attendance.date"))}>
          <Input id="h-date" type="date" value={form.on_date} onChange={(e) => setForm((x) => ({ ...x, on_date: e.target.value }))} />
        </Field>
        <Field label={t("holidays.appliesTo")} htmlFor="h-branch" error={f("branch_id", t("holidays.appliesTo"))}>
          <Select id="h-branch" value={form.branch_id} onChange={(e) => setForm((x) => ({ ...x, branch_id: e.target.value }))}>
            <option value="">{t("holidays.allBranches")}</option>
            {branches.map((b) => (
              <option key={b.id} value={b.id}>
                {b.name}
              </option>
            ))}
          </Select>
        </Field>
        <label className="flex items-start gap-2.5 text-[13px] sm:col-span-2">
          <input type="checkbox" className="mt-0.5 size-4 accent-[var(--accent)]" checked={form.is_optional} onChange={(e) => setForm((x) => ({ ...x, is_optional: e.target.checked }))} />
          <span>
            <span className="block font-medium">{t("holidays.optional")}</span>
            <span className="text-ink-muted">{t("holidays.optionalHint")}</span>
          </span>
        </label>
      </form>
    </Dialog>
  );
}

export default function HolidaysPage() {
  const { t, locale } = useI18n();
  const { api, active, can } = useCompany();
  const [year, setYear] = useState(new Date().getFullYear());
  const [adding, setAdding] = useState(false);
  const [deleting, setDeleting] = useState<Holiday | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();
  const canManage = can("hr.holidays.manage");

  const fetcher = useCallback(() => api<Holiday[]>(`/api/v1/holidays?year=${year}`), [api, year]);
  const { data, loading, error, reload } = useResource(active ? fetcher : null);
  const branchFetcher = useCallback(() => api<Branch[]>("/api/v1/branches"), [api]);
  const branches = useResource(active && canManage ? branchFetcher : null);

  const byMonth = useMemo(() => {
    const m = new Map<number, Holiday[]>();
    for (const h of data ?? []) {
      const k = parseDate(h.on_date).getMonth();
      m.set(k, [...(m.get(k) ?? []), h]);
    }
    return [...m.entries()];
  }, [data]);
  const today = isoDate(new Date());

  const remove = async () => {
    if (!deleting) return;
    setBusy(true);
    setErr(undefined);
    try {
      await api(`/api/v1/holidays/${deleting.id}`, { method: "DELETE" });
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
        title={t("nav.holidays")}
        description={t("holidays.subtitle")}
        actions={
          <>
            <div className="flex items-center rounded-md border border-border bg-surface-raised shadow-card">
              <Button variant="ghost" size="icon" onClick={() => setYear((y) => y - 1)} aria-label={t("holidays.prevYear")}>
                <ChevronLeft className="size-4" />
              </Button>
              <span className="w-14 text-center font-mono text-[14px] font-medium tabular-nums">{year}</span>
              <Button variant="ghost" size="icon" onClick={() => setYear((y) => y + 1)} aria-label={t("holidays.nextYear")}>
                <ChevronRight className="size-4" />
              </Button>
            </div>
            {canManage && (
              <Button variant="primary" onClick={() => setAdding(true)}>
                <Plus className="size-4" aria-hidden />
                {t("holidays.add")}
              </Button>
            )}
          </>
        }
      />
      {error ? (
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      ) : loading && !data ? (
        <Card>
          <SkeletonRows rows={4} />
        </Card>
      ) : !data?.length ? (
        <Card>
          <EmptyState icon={CalendarDays} title={t("holidays.empty", { year })} description={canManage ? t("holidays.emptyHint") : undefined} />
        </Card>
      ) : (
        <div className="grid gap-4 md:grid-cols-2 xl:grid-cols-3">
          {byMonth.map(([month, list]) => (
            <Card key={month} className="p-5">
              <h2 className="mb-3 text-[12px] font-semibold tracking-wide text-ink-subtle uppercase">
                {new Intl.DateTimeFormat(intlLocale[locale], { month: "long" }).format(new Date(year, month, 1))}
              </h2>
              <ul className="flex flex-col gap-2.5">
                {list.map((h) => {
                  const d = parseDate(h.on_date);
                  const past = h.on_date < today;
                  return (
                    <li key={h.id} className={`group flex items-center gap-3 ${past ? "opacity-60" : ""}`}>
                      <div className="grid w-11 shrink-0 place-items-center rounded-lg border border-border bg-surface-sunken py-1">
                        <span className="font-mono text-[16px] leading-5 font-semibold tabular-nums">{d.getDate()}</span>
                        <span className="text-[10px] text-ink-subtle uppercase">{formatDate(locale, h.on_date, { weekday: "short" })}</span>
                      </div>
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-[13.5px] font-medium">{h.name}</div>
                        <div className="flex flex-wrap gap-1.5 pt-0.5">
                          <Badge tone={h.branch_name ? "info" : "accent"}>{h.branch_name ?? t("holidays.allBranches")}</Badge>
                          {h.is_optional && <Badge>{t("holidays.optionalShort")}</Badge>}
                        </div>
                      </div>
                      {canManage && (
                        <Button
                          variant="ghost"
                          size="icon"
                          className="opacity-100 sm:opacity-0 sm:group-focus-within:opacity-100 sm:group-hover:opacity-100"
                          onClick={() => setDeleting(h)}
                          aria-label={t("common.deleteItem", { name: h.name })}
                        >
                          <Trash2 className="size-4" />
                        </Button>
                      )}
                    </li>
                  );
                })}
              </ul>
            </Card>
          ))}
        </div>
      )}
      <AddHoliday open={adding} year={year} branches={branches.data ?? []} onClose={() => setAdding(false)} onSaved={() => void reload()} />
      <ConfirmDialog
        open={!!deleting}
        onClose={() => setDeleting(null)}
        onConfirm={() => void remove()}
        title={t("holidays.deleteTitle", { name: deleting?.name ?? "" })}
        description={t("holidays.deleteBody")}
        confirmLabel={t("common.delete")}
        busy={busy}
        error={err}
      />
    </>
  );
}
