"use client";

import { useCallback, useState, type FormEvent } from "react";
import { CalendarCheck2, CalendarPlus, Check, Pencil, Plus, Tags, X } from "lucide-react";

import { MemberAvatar } from "@/components/org/member-avatar";
import { Badge, type BadgeTone } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { Tabs } from "@/components/ui/tabs";
import type { LeaveBalance, LeaveRequest, LeaveStatus, LeaveType } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { formatDays, formatRange, isoDate } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

const STATUS_TONE: Record<LeaveStatus, BadgeTone> = { pending: "warning", approved: "success", rejected: "danger", cancelled: "neutral" };

function BalanceCards({ balances }: { balances: LeaveBalance[] }) {
  const { t } = useI18n();
  return (
    <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
      {balances.map((b) => {
        const limit = b.annual_allowance;
        const usedPct = limit ? Math.min(100, (b.used / limit) * 100) : 0;
        const pendPct = limit ? Math.min(100 - usedPct, (b.pending / limit) * 100) : 0;
        return (
          <Card key={b.leave_type_id} className="p-4">
            <div className="flex items-center gap-2">
              <span className="size-2.5 rounded-full" style={{ background: b.color }} aria-hidden />
              <span className="truncate text-[13px] font-medium">{b.name}</span>
              {!b.is_paid && <Badge className="ml-auto">{t("leave.unpaid")}</Badge>}
            </div>
            <div className="mt-3 flex items-baseline gap-1.5">
              <span className="font-mono text-[26px] font-semibold tabular-nums">{b.available === null ? "∞" : formatDays(b.available)}</span>
              <span className="text-[12.5px] text-ink-muted">{limit === null ? t("leave.unlimited") : t("leave.ofDaysLeft", { total: formatDays(limit) })}</span>
            </div>
            {limit !== null && (
              <div className="mt-3 flex h-1.5 overflow-hidden rounded-full bg-surface-sunken" aria-hidden>
                <div style={{ width: `${usedPct}%`, background: b.color }} />
                <div style={{ width: `${pendPct}%`, background: b.color, opacity: 0.35 }} />
              </div>
            )}
            <div className="mt-2 text-[12px] text-ink-subtle">
              {t("leave.usedPending", { used: formatDays(b.used), pending: formatDays(b.pending) })}
            </div>
          </Card>
        );
      })}
    </div>
  );
}

function RequestDialog({ open, types, onClose, onSaved }: { open: boolean; types: LeaveType[]; onClose: () => void; onSaved: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const today = isoDate(new Date());
  const blank = { leave_type_id: "", start_date: today, end_date: today, half_day: false, reason: "" };
  const [form, setForm] = useState(blank);
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [wasOpen, setWasOpen] = useState(false);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) {
      setForm({ ...blank, leave_type_id: types.find((x) => x.is_active)?.id ?? "" });
      setErrors({ fields: {} });
    }
  }
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      await api("/api/v1/leave-requests", { method: "POST", body: { ...form, half_day: form.half_day && form.start_date === form.end_date } });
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
      title={t("leave.request")}
      description={t("leave.requestHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="leave-form" variant="primary" loading={busy}>
            {t("leave.submit")}
          </Button>
        </>
      }
    >
      <form id="leave-form" onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-2">
        {errors.form && (
          <div className="sm:col-span-2">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        <Field label={t("leave.type")} htmlFor="l-type" className="sm:col-span-2" error={f("leave_type_id", t("leave.type"))}>
          <Select id="l-type" value={form.leave_type_id} onChange={(e) => setForm((x) => ({ ...x, leave_type_id: e.target.value }))}>
            {types
              .filter((x) => x.is_active)
              .map((x) => (
                <option key={x.id} value={x.id}>
                  {x.name}
                </option>
              ))}
          </Select>
        </Field>
        <Field label={t("leave.from")} htmlFor="l-from" error={f("start_date", t("leave.from"))}>
          <Input
            id="l-from"
            type="date"
            value={form.start_date}
            onChange={(e) => setForm((x) => ({ ...x, start_date: e.target.value, end_date: x.end_date < e.target.value ? e.target.value : x.end_date }))}
          />
        </Field>
        <Field label={t("leave.to")} htmlFor="l-to" error={f("end_date", t("leave.to"))}>
          <Input id="l-to" type="date" min={form.start_date} value={form.end_date} onChange={(e) => setForm((x) => ({ ...x, end_date: e.target.value }))} />
        </Field>
        <label className="flex items-center gap-2.5 text-[13px] sm:col-span-2">
          <input
            type="checkbox"
            className="size-4 accent-[var(--accent)]"
            checked={form.half_day && form.start_date === form.end_date}
            disabled={form.start_date !== form.end_date}
            onChange={(e) => setForm((x) => ({ ...x, half_day: e.target.checked }))}
          />
          {t("leave.halfDay")}
        </label>
        <Field label={t("leave.reason")} htmlFor="l-reason" className="sm:col-span-2" error={f("reason", t("leave.reason"))}>
          <Input id="l-reason" value={form.reason} onChange={(e) => setForm((x) => ({ ...x, reason: e.target.value }))} />
        </Field>
        <p className="text-[12px] text-ink-subtle sm:col-span-2">{t("leave.countHint")}</p>
      </form>
    </Dialog>
  );
}

function RequestList({ rows, team, onChanged }: { rows: LeaveRequest[]; team: boolean; onChanged: () => void }) {
  const { t, locale } = useI18n();
  const { api } = useCompany();
  const [deciding, setDeciding] = useState<{ r: LeaveRequest; approve: boolean } | null>(null);
  const [note, setNote] = useState("");
  const [cancelling, setCancelling] = useState<LeaveRequest | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();

  const decide = async () => {
    if (!deciding) return;
    setBusy(true);
    setErr(undefined);
    try {
      await api(`/api/v1/leave-requests/${deciding.r.id}/decision`, { method: "POST", body: { version: deciding.r.version, approve: deciding.approve, note } });
      setDeciding(null);
      onChanged();
    } catch (e) {
      setErr(toFormErrors(e).form);
    } finally {
      setBusy(false);
    }
  };
  const cancel = async () => {
    if (!cancelling) return;
    setBusy(true);
    setErr(undefined);
    try {
      await api(`/api/v1/leave-requests/${cancelling.id}/cancel`, { method: "POST", body: { version: cancelling.version } });
      setCancelling(null);
      onChanged();
    } catch (e) {
      setErr(toFormErrors(e).form);
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <Card>
        <ul className="divide-y divide-border">
          {rows.map((r) => (
            <li key={r.id} className="flex flex-col gap-3 px-4 py-3.5 sm:flex-row sm:items-center sm:px-5">
              <div className="flex min-w-0 flex-1 items-center gap-3">
                {team ? (
                  <MemberAvatar name={r.full_name} seed={r.user_id} size="sm" />
                ) : (
                  <span className="size-2.5 shrink-0 rounded-full" style={{ background: r.leave_type_color }} aria-hidden />
                )}
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[13.5px]">
                    {team && <span className="font-medium">{r.full_name}</span>}
                    <span className={team ? "text-ink-muted" : "font-medium"}>{r.leave_type_name}</span>
                    <Badge tone={STATUS_TONE[r.status]}>{t(`leave.status.${r.status}`)}</Badge>
                  </div>
                  <div className="mt-0.5 text-[12.5px] text-ink-muted">
                    {formatRange(locale, r.start_date, r.end_date)} · {t("leave.days", { count: formatDays(r.days) })}
                    {r.half_day && ` · ${t("leave.halfDay")}`}
                  </div>
                  {(r.reason || r.decision_note) && (
                    <div className="mt-1 truncate text-[12.5px] text-ink-subtle">
                      {r.reason && <>“{r.reason}”</>}
                      {r.decision_note && (
                        <>
                          {r.reason && " · "}
                          {r.decided_by_name}: {r.decision_note}
                        </>
                      )}
                    </div>
                  )}
                </div>
              </div>
              {(r.can_decide || r.can_cancel) && (
                <div className="flex shrink-0 gap-2 sm:justify-end">
                  {r.can_decide && (
                    <>
                      <Button size="sm" variant="primary" onClick={() => { setNote(""); setErr(undefined); setDeciding({ r, approve: true }); }}>
                        <Check className="size-4" aria-hidden />
                        {t("leave.approve")}
                      </Button>
                      <Button size="sm" onClick={() => { setNote(""); setErr(undefined); setDeciding({ r, approve: false }); }}>
                        <X className="size-4" aria-hidden />
                        {t("leave.reject")}
                      </Button>
                    </>
                  )}
                  {r.can_cancel && !r.can_decide && (
                    <Button size="sm" variant="ghost" onClick={() => { setErr(undefined); setCancelling(r); }}>
                      {t("leave.cancel")}
                    </Button>
                  )}
                </div>
              )}
            </li>
          ))}
        </ul>
      </Card>
      <Dialog
        open={!!deciding}
        onClose={() => setDeciding(null)}
        title={deciding?.approve ? t("leave.approveTitle", { name: deciding.r.full_name }) : t("leave.rejectTitle", { name: deciding?.r.full_name ?? "" })}
        description={deciding ? `${deciding.r.leave_type_name} · ${formatRange(locale, deciding.r.start_date, deciding.r.end_date)} · ${t("leave.days", { count: formatDays(deciding.r.days) })}` : undefined}
        footer={
          <>
            <Button variant="ghost" onClick={() => setDeciding(null)}>
              {t("common.cancel")}
            </Button>
            <Button variant={deciding?.approve ? "primary" : "danger"} loading={busy} onClick={() => void decide()}>
              {deciding?.approve ? t("leave.approve") : t("leave.reject")}
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-3">
          {err && <Alert tone="danger">{err}</Alert>}
          <Field label={t("leave.note")} htmlFor="d-note" hint={t("leave.noteHint")}>
            <Input id="d-note" value={note} onChange={(e) => setNote(e.target.value)} autoFocus />
          </Field>
        </div>
      </Dialog>
      <ConfirmDialog
        open={!!cancelling}
        onClose={() => setCancelling(null)}
        onConfirm={() => void cancel()}
        title={t("leave.cancelTitle")}
        description={cancelling ? `${cancelling.leave_type_name} · ${formatRange(locale, cancelling.start_date, cancelling.end_date)}` : ""}
        confirmLabel={t("leave.cancel")}
        busy={busy}
        error={err}
      />
    </>
  );
}

function TypeDialog({ value, open, onClose, onSaved }: { value: LeaveType | null; open: boolean; onClose: () => void; onSaved: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [form, setForm] = useState({ name: "", code: "", allowance: "", is_paid: true, color: "#0F6E5F", is_active: true });
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [key, setKey] = useState<string>();
  const k = open ? (value?.id ?? "new") : undefined;
  if (k !== key) {
    setKey(k);
    setErrors({ fields: {} });
    setForm(
      value
        ? { name: value.name, code: value.code, allowance: value.annual_allowance?.toString() ?? "", is_paid: value.is_paid, color: value.color, is_active: value.is_active }
        : { name: "", code: "", allowance: "", is_paid: true, color: "#0F6E5F", is_active: true },
    );
  }
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    const annual_allowance = form.allowance.trim() === "" ? null : Number(form.allowance);
    try {
      if (value)
        await api(`/api/v1/leave-types/${value.id}`, {
          method: "PATCH",
          body: { version: value.version, name: form.name, annual_allowance, is_paid: form.is_paid, color: form.color, is_active: form.is_active },
        });
      else await api("/api/v1/leave-types", { method: "POST", body: { name: form.name, code: form.code, annual_allowance, is_paid: form.is_paid, color: form.color } });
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
      title={value ? t("leave.editType") : t("leave.addType")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="lt-form" variant="primary" loading={busy}>
            {t("common.save")}
          </Button>
        </>
      }
    >
      <form id="lt-form" onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-[1fr_120px]">
        {errors.form && (
          <div className="sm:col-span-2">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        <Field label={t("org.field.name")} htmlFor="lt-name" error={f("name", t("org.field.name"))}>
          <Input id="lt-name" value={form.name} onChange={(e) => setForm((x) => ({ ...x, name: e.target.value }))} autoFocus />
        </Field>
        <Field label={t("org.field.code")} htmlFor="lt-code" error={f("code", t("org.field.code"))}>
          <Input id="lt-code" value={form.code} disabled={!!value} className="font-mono" onChange={(e) => setForm((x) => ({ ...x, code: e.target.value.toUpperCase() }))} />
        </Field>
        <Field label={t("leave.allowance")} htmlFor="lt-allow" hint={t("leave.allowanceHint")} error={f("annual_allowance", t("leave.allowance"))}>
          <Input id="lt-allow" inputMode="decimal" value={form.allowance} onChange={(e) => setForm((x) => ({ ...x, allowance: e.target.value }))} className="font-mono" />
        </Field>
        <Field label={t("leave.color")} htmlFor="lt-color" error={f("color", t("leave.color"))}>
          <Input id="lt-color" type="color" value={form.color} onChange={(e) => setForm((x) => ({ ...x, color: e.target.value }))} className="h-9 p-1" />
        </Field>
        <label className="flex items-center gap-2.5 text-[13px] sm:col-span-2">
          <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={form.is_paid} onChange={(e) => setForm((x) => ({ ...x, is_paid: e.target.checked }))} />
          {t("leave.paid")}
        </label>
        {value && (
          <label className="flex items-center gap-2.5 text-[13px] sm:col-span-2">
            <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={form.is_active} onChange={(e) => setForm((x) => ({ ...x, is_active: e.target.checked }))} />
            {t("leave.activeHint")}
          </label>
        )}
      </form>
    </Dialog>
  );
}

type Tab = "mine" | "approvals" | "types";

export default function LeavePage() {
  const { t } = useI18n();
  const { api, active, can } = useCompany();
  const thisYear = new Date().getFullYear();
  const [year, setYear] = useState(thisYear);
  const [tab, setTab] = useState<Tab>("mine");
  const [requesting, setRequesting] = useState(false);
  const [typeEdit, setTypeEdit] = useState<{ value: LeaveType | null } | null>(null);
  const canTeam = can("hr.leave.view") || can("hr.leave.approve");
  const canConfigure = can("hr.leave.configure");

  const typesFetcher = useCallback(() => api<LeaveType[]>("/api/v1/leave-types"), [api]);
  const types = useResource(active ? typesFetcher : null);
  const balFetcher = useCallback(() => api<LeaveBalance[]>(`/api/v1/leave/balances?year=${year}`), [api, year]);
  const balances = useResource(active ? balFetcher : null);
  const mineFetcher = useCallback(() => api<LeaveRequest[]>("/api/v1/leave-requests?view=mine"), [api]);
  const mine = useResource(active ? mineFetcher : null);
  const teamFetcher = useCallback(() => api<LeaveRequest[]>("/api/v1/leave-requests?view=team"), [api]);
  const team = useResource(active && canTeam ? teamFetcher : null);
  const pending = (team.data ?? []).filter((r) => r.can_decide).length;

  const reloadAll = () => {
    void balances.reload();
    void mine.reload();
    if (canTeam) void team.reload();
  };

  const tabs: { key: Tab; label: string; count?: number }[] = [{ key: "mine", label: t("leave.tab.mine") }];
  if (canTeam) tabs.push({ key: "approvals", label: t("leave.tab.approvals"), count: pending });
  if (canConfigure) tabs.push({ key: "types", label: t("leave.tab.types") });

  return (
    <>
      <PageHeader
        title={t("nav.leave")}
        description={t("leave.subtitle")}
        actions={
          <Button variant="primary" onClick={() => setRequesting(true)} disabled={!types.data?.some((x) => x.is_active)}>
            <CalendarPlus className="size-4" aria-hidden />
            {t("leave.request")}
          </Button>
        }
      />
      {tabs.length > 1 && <Tabs label={t("nav.leave")} value={tab} onChange={setTab} items={tabs} className="mb-5" />}

      {tab === "mine" && (
        <div className="flex flex-col gap-5">
          <div className="flex items-center justify-between gap-3">
            <h2 className="text-[15px] font-semibold">{t("leave.balances")}</h2>
            <Select aria-label={t("leave.year")} value={year} onChange={(e) => setYear(Number(e.target.value))} className="h-8 w-28 text-[13px]">
              {[thisYear - 1, thisYear, thisYear + 1].map((y) => (
                <option key={y} value={y}>
                  {y}
                </option>
              ))}
            </Select>
          </div>
          {balances.error ? (
            <Alert tone="danger">{toFormErrors(balances.error).form}</Alert>
          ) : balances.data ? (
            <BalanceCards balances={balances.data} />
          ) : (
            <SkeletonRows rows={1} />
          )}
          <h2 className="text-[15px] font-semibold">{t("leave.myRequests")}</h2>
          {mine.error ? (
            <Alert tone="danger">{toFormErrors(mine.error).form}</Alert>
          ) : !mine.data ? (
            <Card>
              <SkeletonRows rows={3} />
            </Card>
          ) : !mine.data.length ? (
            <Card>
              <EmptyState icon={CalendarCheck2} title={t("leave.none")} description={t("leave.noneHint")} />
            </Card>
          ) : (
            <RequestList rows={mine.data} team={false} onChanged={reloadAll} />
          )}
        </div>
      )}

      {tab === "approvals" &&
        (team.error ? (
          <Alert tone="danger">{toFormErrors(team.error).form}</Alert>
        ) : !team.data ? (
          <Card>
            <SkeletonRows rows={3} />
          </Card>
        ) : !team.data.length ? (
          <Card>
            <EmptyState icon={CalendarCheck2} title={t("leave.noTeam")} />
          </Card>
        ) : (
          <RequestList rows={team.data} team onChanged={reloadAll} />
        ))}

      {tab === "types" && (
        <Card>
          <div className="flex items-center justify-between border-b border-border px-5 py-3">
            <h2 className="text-[14px] font-semibold">{t("leave.tab.types")}</h2>
            <Button size="sm" onClick={() => setTypeEdit({ value: null })}>
              <Plus className="size-4" aria-hidden />
              {t("leave.addType")}
            </Button>
          </div>
          {!types.data?.length ? (
            <EmptyState icon={Tags} title={t("leave.noTypes")} />
          ) : (
            <ul className="divide-y divide-border">
              {types.data.map((x) => (
                <li key={x.id} className="flex items-center gap-3 px-5 py-3">
                  <span className="size-2.5 shrink-0 rounded-full" style={{ background: x.color }} aria-hidden />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2 text-[13.5px]">
                      <span className="font-medium">{x.name}</span>
                      <span className="font-mono text-[11.5px] text-ink-subtle">{x.code}</span>
                      {!x.is_paid && <Badge>{t("leave.unpaid")}</Badge>}
                      {!x.is_active && <Badge>{t("status.inactive")}</Badge>}
                    </div>
                    <div className="text-[12.5px] text-ink-muted">
                      {x.annual_allowance === null ? t("leave.unlimited") : t("leave.perYear", { count: formatDays(x.annual_allowance) })}
                    </div>
                  </div>
                  <Button variant="ghost" size="icon" aria-label={t("common.editItem", { name: x.name })} onClick={() => setTypeEdit({ value: x })}>
                    <Pencil className="size-4" />
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </Card>
      )}

      <RequestDialog open={requesting} types={types.data ?? []} onClose={() => setRequesting(false)} onSaved={reloadAll} />
      <TypeDialog
        open={!!typeEdit}
        value={typeEdit?.value ?? null}
        onClose={() => setTypeEdit(null)}
        onSaved={() => {
          void types.reload();
          void balances.reload();
        }}
      />
    </>
  );
}
