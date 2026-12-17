"use client";

import { useCallback, useMemo, useState } from "react";
import { ChevronLeft, ChevronRight, Pencil, Plus, Target, Trash2 } from "lucide-react";

import { useMembers } from "@/components/crm/hooks";
import { OwnerSelect } from "@/components/crm/owner-select";
import { MemberAvatar } from "@/components/org/member-avatar";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import type { SalesTarget, TargetList } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { formatMoney } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { monthRange } from "@/lib/sales";
import { useResource } from "@/lib/use-resource";

type Form = { user_id: string; period_start: string; period_end: string; amount: string; commission_rate: string; note: string };

function TargetDialog({
  open,
  target,
  defaults,
  onClose,
  onSaved,
}: {
  open: boolean;
  target: SalesTarget | null;
  defaults: { from: string; to: string };
  onClose: () => void;
  onSaved: () => void;
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const { members } = useMembers();
  const [form, setForm] = useState<Form | null>(null);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const [lastOpen, setLastOpen] = useState(false);

  if (open !== lastOpen) {
    setLastOpen(open);
    if (open) {
      setErrors({ fields: {} });
      setForm({
        user_id: target?.user_id ?? members[0]?.user_id ?? "",
        period_start: target?.period_start ?? defaults.from,
        period_end: target?.period_end ?? defaults.to,
        amount: target?.amount ?? "",
        commission_rate: target ? target.commission_rate.replace(/\.?0+$/, "") : "",
        note: target?.note ?? "",
      });
    }
  }
  if (!form) return null;
  const set = (p: Partial<Form>) => setForm({ ...form, ...p });

  const submit = async () => {
    setBusy(true);
    setErrors({ fields: {} });
    try {
      if (target) {
        await api(`/api/v1/sales-targets/${target.id}`, {
          method: "PATCH",
          body: {
            version: target.version,
            period_start: form.period_start,
            period_end: form.period_end,
            amount: form.amount,
            commission_rate: form.commission_rate || "0",
            note: form.note.trim() || null,
          },
        });
      } else {
        await api("/api/v1/sales-targets", {
          method: "POST",
          body: {
            user_id: form.user_id,
            period_start: form.period_start,
            period_end: form.period_end,
            amount: form.amount,
            commission_rate: form.commission_rate || undefined,
            note: form.note.trim() || undefined,
          },
        });
      }
      onSaved();
      onClose();
    } catch (e) {
      setErrors(toFormErrors(e));
    } finally {
      setBusy(false);
    }
  };

  const f = errors.fields;
  return (
    <Dialog
      open={open}
      onClose={onClose}
      side
      title={target ? t("sales.targets.edit") : t("sales.targets.new")}
      description={t("sales.targets.dialogHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={() => void submit()} loading={busy} disabled={!form.user_id || !form.amount}>
            {target ? t("common.save") : t("sales.targets.create")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        <Field label={t("sales.targets.person")} htmlFor="target-user" error={fieldMessage(t("sales.targets.person"), f.user_id)}>
          {target ? <Input id="target-user" value={target.user_name} disabled /> : <OwnerSelect id="target-user" value={form.user_id} onChange={(v) => set({ user_id: v })} members={members} />}
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label={t("sales.targets.from")} htmlFor="target-from" error={fieldMessage(t("sales.targets.from"), f.period_start)}>
            <Input id="target-from" type="date" value={form.period_start} onChange={(e) => set({ period_start: e.target.value })} />
          </Field>
          <Field label={t("sales.targets.to")} htmlFor="target-to" error={fieldMessage(t("sales.targets.to"), f.period_end)}>
            <Input id="target-to" type="date" value={form.period_end} min={form.period_start} onChange={(e) => set({ period_end: e.target.value })} />
          </Field>
        </div>
        <Field label={t("sales.targets.amount")} htmlFor="target-amount" error={fieldMessage(t("sales.targets.amount"), f.amount)}>
          <Input id="target-amount" inputMode="decimal" value={form.amount} onChange={(e) => set({ amount: e.target.value })} className="font-mono" />
        </Field>
        <Field label={t("sales.targets.commission")} htmlFor="target-rate" hint={t("sales.targets.commissionHint")} error={fieldMessage(t("sales.targets.commission"), f.commission_rate)}>
          <Input id="target-rate" inputMode="decimal" value={form.commission_rate} placeholder="0" onChange={(e) => set({ commission_rate: e.target.value })} className="font-mono" />
        </Field>
        <Field label={t("sales.targets.note")} htmlFor="target-note" error={fieldMessage(t("sales.targets.note"), f.note)}>
          <Input id="target-note" value={form.note} maxLength={500} onChange={(e) => set({ note: e.target.value })} />
        </Field>
      </div>
    </Dialog>
  );
}

export default function TargetsPage() {
  const { t, locale } = useI18n();
  const { api, active, can } = useCompany();
  const { members } = useMembers();
  const [month, setMonth] = useState(() => {
    const d = new Date();
    return new Date(d.getFullYear(), d.getMonth(), 1);
  });
  const range = useMemo(() => monthRange(month), [month]);
  const allowed = can("sales.targets.view");
  const fetcher = useCallback(() => api<TargetList>(`/api/v1/sales-targets${query({ from: range.from, to: range.to })}`), [api, range]);
  const { data, error, loading, reload } = useResource(active && allowed ? fetcher : null);
  const [editing, setEditing] = useState<SalesTarget | null>(null);
  const [creating, setCreating] = useState(false);
  const [deleting, setDeleting] = useState<SalesTarget | null>(null);
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState<string>();

  const shift = (d: number) => setMonth((m) => new Date(m.getFullYear(), m.getMonth() + d, 1));
  const label = new Intl.DateTimeFormat(locale, { month: "long", year: "numeric" }).format(month);

  const remove = async () => {
    if (!deleting) return;
    setBusy(true);
    try {
      await api(`/api/v1/sales-targets/${deleting.id}`, { method: "DELETE" });
      setDeleting(null);
      void reload();
    } catch (e) {
      setActionError(toFormErrors(e).form);
      setDeleting(null);
    } finally {
      setBusy(false);
    }
  };

  const totals = useMemo(() => {
    const list = data?.data ?? [];
    if (!list.length || new Set(list.map((x) => x.currency)).size !== 1) return null;
    const sum = (k: "amount" | "achieved" | "commission") => list.reduce((a, x) => a + Math.round(Number(x[k]) * 100), 0) / 100;
    return { currency: list[0]?.currency ?? "", amount: sum("amount"), achieved: sum("achieved"), commission: sum("commission") };
  }, [data]);

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.sales")}
        title={t("nav.targets")}
        description={t("sales.targets.subtitle")}
        actions={
          data?.can_manage && (
            <Button variant="primary" onClick={() => setCreating(true)} disabled={!members.length}>
              <Plus className="size-4" aria-hidden />
              {t("sales.targets.new")}
            </Button>
          )
        }
      />
      {!allowed ? (
        <Alert tone="info">{t("sales.noAccess")}</Alert>
      ) : (
        <>
          <div className="mb-4 flex flex-wrap items-center gap-3">
            <div className="flex items-center gap-1 rounded-md border border-border bg-surface-raised p-0.5 shadow-card">
              <Button variant="ghost" size="icon" onClick={() => shift(-1)} aria-label={t("sales.targets.prev")}>
                <ChevronLeft className="size-4" />
              </Button>
              <span className="min-w-36 text-center text-[13.5px] font-medium" aria-live="polite">
                {label}
              </span>
              <Button variant="ghost" size="icon" onClick={() => shift(1)} aria-label={t("sales.targets.next")}>
                <ChevronRight className="size-4" />
              </Button>
            </div>
            {totals && (
              <p className="text-[13px] text-ink-muted">
                {t("sales.targets.teamTotal", {
                  achieved: formatMoney(locale, totals.achieved.toFixed(2), totals.currency),
                  target: formatMoney(locale, totals.amount.toFixed(2), totals.currency),
                })}
              </p>
            )}
          </div>
          {actionError && (
            <div className="mb-4">
              <Alert tone="danger">{actionError}</Alert>
            </div>
          )}
          {error ? (
            <Alert tone="danger">{toFormErrors(error).form}</Alert>
          ) : loading && !data ? (
            <Card>
              <SkeletonRows rows={4} />
            </Card>
          ) : !data?.data.length ? (
            <Card>
              <EmptyState icon={Target} title={t("sales.targets.empty")} description={data?.can_manage ? t("sales.targets.emptyHint") : undefined} />
            </Card>
          ) : (
            <div className="grid gap-3 md:grid-cols-2">
              {data.data.map((x) => {
                const pct = Number(x.achieved_pct);
                const money = (v: string) => formatMoney(locale, v, x.currency);
                return (
                  <Card key={x.id} className="p-5">
                    <div className="flex items-start gap-3">
                      <MemberAvatar name={x.user_name} seed={x.user_id} />
                      <div className="min-w-0 flex-1">
                        <p className="truncate text-[14px] font-semibold">{x.user_name}</p>
                        <p className="text-[12px] text-ink-subtle">
                          {x.period_start} → {x.period_end}
                          {x.note ? ` · ${x.note}` : ""}
                        </p>
                      </div>
                      {x.can_manage && (
                        <div className="flex">
                          <Button variant="ghost" size="icon" onClick={() => setEditing(x)} aria-label={t("common.editItem", { name: x.user_name })}>
                            <Pencil className="size-4" />
                          </Button>
                          <Button variant="ghost" size="icon" onClick={() => setDeleting(x)} aria-label={t("common.deleteItem", { name: x.user_name })}>
                            <Trash2 className="size-4" />
                          </Button>
                        </div>
                      )}
                    </div>
                    <div className="mt-4 flex items-end justify-between gap-3">
                      <p className="font-mono text-[20px] font-semibold tracking-tight tabular-nums">{money(x.achieved)}</p>
                      <p className="text-[12.5px] text-ink-muted">{t("sales.targets.of", { amount: money(x.amount) })}</p>
                    </div>
                    <div
                      className="mt-2 h-2 overflow-hidden rounded-full bg-surface-sunken"
                      role="progressbar"
                      aria-valuemin={0}
                      aria-valuemax={100}
                      aria-valuenow={Math.min(100, Math.round(pct))}
                      aria-label={t("sales.targets.progress", { name: x.user_name })}
                    >
                      <div className={cn("h-full rounded-full transition-[width]", pct >= 100 ? "bg-success" : "bg-accent")} style={{ width: `${Math.min(100, pct)}%` }} />
                    </div>
                    <dl className="mt-3 grid grid-cols-3 gap-2 text-[12px]">
                      <div>
                        <dt className="text-ink-subtle">{t("sales.targets.achievedPct")}</dt>
                        <dd className={cn("font-mono text-[13px] font-medium tabular-nums", pct >= 100 && "text-success")}>{x.achieved_pct}%</dd>
                      </div>
                      <div>
                        <dt className="text-ink-subtle">{t("sales.targets.ordersWon")}</dt>
                        <dd className="font-mono text-[13px] font-medium tabular-nums">
                          {x.orders_count} / {x.won_count}
                        </dd>
                      </div>
                      <div>
                        <dt className="text-ink-subtle">{t("sales.targets.commissionEarned", { rate: x.commission_rate.replace(/\.?0+$/, "") })}</dt>
                        <dd className="font-mono text-[13px] font-medium tabular-nums">{money(x.commission)}</dd>
                      </div>
                    </dl>
                  </Card>
                );
              })}
            </div>
          )}
        </>
      )}
      <TargetDialog open={creating || !!editing} target={editing} defaults={range} onClose={() => {
          setCreating(false);
          setEditing(null);
        }} onSaved={() => void reload()} />
      <ConfirmDialog
        open={!!deleting}
        onClose={() => setDeleting(null)}
        onConfirm={() => void remove()}
        title={t("sales.targets.delete")}
        description={t("sales.targets.deleteConfirm", { name: deleting?.user_name ?? "" })}
        confirmLabel={t("common.delete")}
        busy={busy}
      />
    </>
  );
}
