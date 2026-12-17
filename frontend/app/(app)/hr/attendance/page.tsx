"use client";

import { useCallback, useMemo, useState, type FormEvent } from "react";
import { CalendarClock, Clock, LogIn, LogOut, Pencil, Plus, Sun, Timer } from "lucide-react";

import { MemberAvatar } from "@/components/org/member-avatar";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { Tabs } from "@/components/ui/tabs";
import type { AttendanceRecord, AttendanceToday, Member, MonthSummary } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { formatDate, formatMinutes, formatTime, monthBounds } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

/** Local `HH:MM` of an ISO timestamp, for time inputs. */
function hhmm(iso: string | null): string {
  if (!iso) return "";
  const d = new Date(iso);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** Combine a date and a local time into an ISO timestamp. */
function at(date: string, time: string): string | null {
  if (!time) return null;
  const [y = 1970, m = 1, d = 1] = date.split("-").map(Number);
  const [h = 0, min = 0] = time.split(":").map(Number);
  return new Date(y, m - 1, d, h, min).toISOString();
}

function TodayCard({ today, onChange }: { today: AttendanceToday; onChange: (t: AttendanceToday) => void }) {
  const { t, locale } = useI18n();
  const { api } = useCompany();
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();
  const r = today.record;
  const act = async (what: "check-in" | "check-out") => {
    setBusy(true);
    setErr(undefined);
    try {
      onChange(await api<AttendanceToday>(`/api/v1/attendance/${what}`, { method: "POST" }));
    } catch (e) {
      setErr(toFormErrors(e).form);
    } finally {
      setBusy(false);
    }
  };
  const state = !r?.check_in ? "out" : !r.check_out ? "in" : "done";
  return (
    <Card className="overflow-hidden">
      <div className="flex flex-col gap-5 p-5 sm:flex-row sm:items-center sm:justify-between sm:p-6">
        <div className="flex items-center gap-4">
          <div className={`grid size-12 shrink-0 place-items-center rounded-xl ${state === "in" ? "bg-success-soft text-success" : "bg-accent-soft text-accent"}`}>
            {state === "in" ? <Timer className="size-6" aria-hidden /> : <Clock className="size-6" aria-hidden />}
          </div>
          <div>
            <div className="text-[12px] font-medium text-ink-subtle">{formatDate(locale, today.work_date, { dateStyle: "full" })}</div>
            <div className="mt-0.5 text-[17px] font-semibold">
              {state === "out" && t("attendance.notIn")}
              {state === "in" && t("attendance.inSince", { time: formatTime(locale, r!.check_in) })}
              {state === "done" && t("attendance.doneFor", { time: formatMinutes(r!.worked_minutes) })}
            </div>
            <div className="mt-1 flex flex-wrap items-center gap-2 text-[12.5px] text-ink-muted">
              {today.shift && (
                <span>
                  {t("attendance.shiftLine", { name: today.shift.name, start: today.shift.start_time, end: today.shift.end_time })}
                </span>
              )}
              {r?.is_late && <Badge tone="warning">{t("attendance.late")}</Badge>}
              {today.holiday && (
                <Badge tone="saffron">
                  <Sun className="size-3" aria-hidden />
                  {today.holiday}
                </Badge>
              )}
              {today.is_day_off && !today.holiday && <Badge>{t("attendance.dayOff")}</Badge>}
            </div>
          </div>
        </div>
        <div className="flex shrink-0 flex-col items-stretch gap-2 sm:items-end">
          {state === "out" && (
            <Button variant="primary" loading={busy} onClick={() => void act("check-in")} className="h-11 px-6 text-[15px]">
              <LogIn className="size-4" aria-hidden />
              {t("attendance.checkIn")}
            </Button>
          )}
          {state === "in" && (
            <Button loading={busy} onClick={() => void act("check-out")} className="h-11 px-6 text-[15px]">
              <LogOut className="size-4" aria-hidden />
              {t("attendance.checkOut")}
            </Button>
          )}
          {state === "done" && (
            <span className="text-[13px] text-ink-muted">
              {formatTime(locale, r!.check_in)} – {formatTime(locale, r!.check_out)}
            </span>
          )}
        </div>
      </div>
      {err && (
        <div className="border-t border-border px-5 py-3 sm:px-6">
          <Alert tone="danger">{err}</Alert>
        </div>
      )}
    </Card>
  );
}

type Correction = { record: AttendanceRecord | null; membership_id: string; work_date: string };

function CorrectionDialog({
  value,
  members,
  onClose,
  onSaved,
}: {
  value: Correction | null;
  members: Member[];
  onClose: () => void;
  onSaved: () => void;
}) {
  const { t, locale } = useI18n();
  const { api } = useCompany();
  const [form, setForm] = useState({ membership_id: "", work_date: "", in: "", out: "", is_late: false, note: "" });
  const [loaded, setLoaded] = useState<Correction | null>(null);
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  if (value !== loaded) {
    setLoaded(value);
    setErrors({ fields: {} });
    if (value)
      setForm({
        membership_id: value.membership_id,
        work_date: value.work_date,
        in: hhmm(value.record?.check_in ?? null),
        out: hhmm(value.record?.check_out ?? null),
        is_late: value.record?.is_late ?? false,
        note: "",
      });
  }
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      await api("/api/v1/attendance", {
        method: "PUT",
        body: {
          membership_id: form.membership_id,
          work_date: form.work_date,
          check_in: at(form.work_date, form.in),
          check_out: at(form.work_date, form.out),
          is_late: form.is_late,
          note: form.note,
          version: value?.record?.version,
        },
      });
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
      open={!!value}
      onClose={onClose}
      title={value?.record ? t("attendance.correct") : t("attendance.addRecord")}
      description={value?.record ? `${value.record.full_name} · ${formatDate(locale, value.work_date)}` : t("attendance.addHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="att-form" variant="primary" loading={busy}>
            {t("common.save")}
          </Button>
        </>
      }
    >
      <form id="att-form" onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-2">
        {errors.form && (
          <div className="sm:col-span-2">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        {!value?.record && (
          <>
            <Field label={t("attendance.person")} htmlFor="a-m" className="sm:col-span-2">
              <Select id="a-m" value={form.membership_id} onChange={(e) => setForm((x) => ({ ...x, membership_id: e.target.value }))}>
                <option value="">{t("attendance.choosePerson")}</option>
                {members.map((m) => (
                  <option key={m.id} value={m.id}>
                    {m.full_name}
                  </option>
                ))}
              </Select>
            </Field>
            <Field label={t("attendance.date")} htmlFor="a-d" className="sm:col-span-2" error={f("work_date", t("attendance.date"))}>
              <Input id="a-d" type="date" value={form.work_date} onChange={(e) => setForm((x) => ({ ...x, work_date: e.target.value }))} />
            </Field>
          </>
        )}
        <Field label={t("attendance.in")} htmlFor="a-in" error={f("check_in", t("attendance.in"))}>
          <Input id="a-in" type="time" value={form.in} onChange={(e) => setForm((x) => ({ ...x, in: e.target.value }))} />
        </Field>
        <Field label={t("attendance.out")} htmlFor="a-out" error={f("check_out", t("attendance.out"))}>
          <Input id="a-out" type="time" value={form.out} onChange={(e) => setForm((x) => ({ ...x, out: e.target.value }))} />
        </Field>
        <label className="flex items-center gap-2.5 text-[13px] sm:col-span-2">
          <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={form.is_late} onChange={(e) => setForm((x) => ({ ...x, is_late: e.target.checked }))} />
          {t("attendance.markLate")}
        </label>
        <Field label={t("attendance.reason")} htmlFor="a-note" className="sm:col-span-2" error={f("note", t("attendance.reason"))}>
          <Input id="a-note" value={form.note} onChange={(e) => setForm((x) => ({ ...x, note: e.target.value }))} placeholder={t("attendance.reasonPlaceholder")} />
        </Field>
      </form>
    </Dialog>
  );
}

export default function AttendancePage() {
  const { t, locale } = useI18n();
  const { api, active, access, can } = useCompany();
  const now = new Date();
  const [month, setMonth] = useState(`${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}`);
  const [view, setView] = useState<"mine" | "team">("mine");
  const [correction, setCorrection] = useState<Correction | null>(null);
  const [y = new Date().getFullYear(), m = 1] = month.split("-").map(Number);
  const { from, to } = monthBounds(y, m);
  const canTeam = can("hr.attendance.view");
  const canEdit = can("hr.attendance.edit");
  const me = access?.membership_id;

  const todayFetcher = useCallback(() => api<AttendanceToday>("/api/v1/attendance/today"), [api]);
  const today = useResource(active ? todayFetcher : null);
  const summaryFetcher = useCallback(() => api<MonthSummary>(`/api/v1/attendance/summary?year=${y}&month=${m}`), [api, y, m]);
  const summary = useResource(active ? summaryFetcher : null);
  const listFetcher = useCallback(
    () => api<AttendanceRecord[]>(`/api/v1/attendance?from=${from}&to=${to}${view === "mine" && me ? `&membership_id=${me}` : ""}`),
    [api, from, to, view, me],
  );
  const list = useResource(active && me ? listFetcher : null);
  const membersFetcher = useCallback(() => api<Member[]>("/api/v1/members?status=active"), [api]);
  const members = useResource(active && canEdit ? membersFetcher : null);
  const others = useMemo(() => (members.data ?? []).filter((x) => x.id !== me), [members.data, me]);

  const refresh = () => {
    void today.reload();
    void summary.reload();
    void list.reload();
  };

  const s = summary.data;
  const stats = [
    { label: t("attendance.present"), value: s ? `${s.present_days}/${s.working_days}` : "—" },
    { label: t("attendance.lateDays"), value: s ? String(s.late_days) : "—" },
    { label: t("attendance.hours"), value: s ? formatMinutes(s.worked_minutes) : "—" },
  ];

  return (
    <>
      <PageHeader
        title={t("nav.attendance")}
        description={t("attendance.subtitle")}
        actions={
          canEdit && (
            <Button onClick={() => setCorrection({ record: null, membership_id: "", work_date: today.data?.work_date ?? to })}>
              <Plus className="size-4" aria-hidden />
              {t("attendance.addRecord")}
            </Button>
          )
        }
      />
      <div className="flex flex-col gap-5">
        {today.error ? (
          <Alert tone="danger">{toFormErrors(today.error).form}</Alert>
        ) : today.data ? (
          <TodayCard today={today.data} onChange={(d) => {
            today.setData(() => d);
            void summary.reload();
            void list.reload();
          }} />
        ) : (
          <Card>
            <SkeletonRows rows={1} />
          </Card>
        )}

        <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
          <div className="flex items-center gap-2">
            <label htmlFor="att-month" className="sr-only">
              {t("attendance.month")}
            </label>
            <Input id="att-month" type="month" value={month} onChange={(e) => e.target.value && setMonth(e.target.value)} className="w-44" />
          </div>
          {canTeam && (
            <Tabs
              label={t("attendance.view")}
              value={view}
              onChange={setView}
              items={[
                { key: "mine", label: t("attendance.mine") },
                { key: "team", label: t("attendance.team") },
              ]}
            />
          )}
        </div>

        {view === "mine" && (
          <div className="grid grid-cols-3 gap-3">
            {stats.map((x) => (
              <Card key={x.label} className="p-4">
                <div className="text-[11px] tracking-wide text-ink-subtle uppercase">{x.label}</div>
                <div className="mt-1 font-mono text-[20px] font-medium tabular-nums">{x.value}</div>
              </Card>
            ))}
          </div>
        )}

        {list.error ? (
          <Alert tone="danger">{toFormErrors(list.error).form}</Alert>
        ) : !list.data ? (
          <Card>
            <SkeletonRows rows={4} />
          </Card>
        ) : !list.data.length ? (
          <Card>
            <EmptyState icon={CalendarClock} title={t("attendance.empty")} description={t("attendance.emptyHint")} />
          </Card>
        ) : (
          <Card className="overflow-x-auto">
            <table className="w-full min-w-[560px] text-[13px]">
              <thead>
                <tr className="border-b border-border text-left text-[11px] tracking-wide text-ink-subtle uppercase">
                  <th className="px-4 py-2.5 font-medium">{t("attendance.date")}</th>
                  {view === "team" && <th className="px-4 py-2.5 font-medium">{t("attendance.person")}</th>}
                  <th className="px-4 py-2.5 font-medium">{t("attendance.in")}</th>
                  <th className="px-4 py-2.5 font-medium">{t("attendance.out")}</th>
                  <th className="px-4 py-2.5 font-medium">{t("attendance.worked")}</th>
                  <th className="px-4 py-2.5" />
                </tr>
              </thead>
              <tbody className="divide-y divide-border">
                {list.data.map((r) => (
                  <tr key={r.id} className="hover:bg-surface-sunken/40">
                    <td className="px-4 py-2.5 whitespace-nowrap">{formatDate(locale, r.work_date, { weekday: "short", day: "numeric", month: "short" })}</td>
                    {view === "team" && (
                      <td className="px-4 py-2.5">
                        <span className="flex items-center gap-2">
                          <MemberAvatar name={r.full_name} seed={r.membership_id} size="sm" />
                          {r.full_name}
                        </span>
                      </td>
                    )}
                    <td className="px-4 py-2.5 font-mono tabular-nums">{formatTime(locale, r.check_in)}</td>
                    <td className="px-4 py-2.5 font-mono tabular-nums">{formatTime(locale, r.check_out)}</td>
                    <td className="px-4 py-2.5 font-mono tabular-nums">{formatMinutes(r.worked_minutes)}</td>
                    <td className="px-4 py-2.5">
                      <span className="flex items-center justify-end gap-1.5">
                        {r.is_late && <Badge tone="warning">{t("attendance.late")}</Badge>}
                        {r.source === "manual" && (
                          <Badge tone="info" title={r.note ?? undefined}>
                            {t("attendance.corrected")}
                          </Badge>
                        )}
                        {canEdit && r.membership_id !== me && (
                          <Button
                            variant="ghost"
                            size="icon"
                            aria-label={t("attendance.correctFor", { name: r.full_name })}
                            onClick={() => setCorrection({ record: r, membership_id: r.membership_id, work_date: r.work_date })}
                          >
                            <Pencil className="size-4" />
                          </Button>
                        )}
                      </span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </Card>
        )}
      </div>
      <CorrectionDialog value={correction} members={others} onClose={() => setCorrection(null)} onSaved={refresh} />
    </>
  );
}
