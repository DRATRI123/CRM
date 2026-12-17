"use client";

import { useCallback, useMemo, useState } from "react";
import Link from "next/link";
import { ChevronLeft, ChevronRight, Hourglass, Plus, X } from "lucide-react";

import { useMembers } from "@/components/crm/hooks";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { useRunningTimer } from "@/components/work/hooks";
import { LogTimeDialog } from "@/components/work/log-time-dialog";
import { RunningTimer } from "@/components/work/timer";
import type { TimeEntry, TimeSheet } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { actionError, toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { isoDate } from "@/lib/sales";
import { addDays, formatMinutes, weekDays, weekStart } from "@/lib/work";
import { useResource } from "@/lib/use-resource";

type Row = { key: string; taskId: string; label: string; taskKey: string | null; color: string | null; project: string | null; days: Map<string, number>; total: number };

export default function TimesheetPage() {
  const { t, locale, formatDate, formatDateTime } = useI18n();
  const { api, active, can } = useCompany();
  const allowed = can("work.tasks.view");
  const { members } = useMembers();
  const today = isoDate(new Date());
  const [monday, setMonday] = useState(() => weekStart(today));
  const [user, setUser] = useState("me");
  const [logging, setLogging] = useState(false);
  const [error, setError] = useState<string>();
  const days = weekDays(monday);
  const fetcher = useCallback(() => api<TimeSheet>(`/api/v1/time-entries${query({ user, from: monday, to: addDays(monday, 6) })}`), [api, user, monday]);
  const res = useResource(active && allowed ? fetcher : null);
  const timer = useRunningTimer();
  const sheet = res.data;
  const many = user !== "me";

  const { rows, perDay } = useMemo(() => {
    const map = new Map<string, Row>();
    const perDay = new Map<string, number>();
    for (const e of sheet?.data ?? []) {
      const day = isoDate(new Date(e.started_at));
      const key = many ? `${e.task_id}:${e.user_id}` : e.task_id;
      const row = map.get(key) ?? {
        key,
        taskId: e.task_id,
        label: many ? `${e.task_title} — ${e.user_name}` : e.task_title,
        taskKey: e.task_key,
        color: e.project_color,
        project: e.project_name,
        days: new Map<string, number>(),
        total: 0,
      };
      row.days.set(day, (row.days.get(day) ?? 0) + e.minutes);
      row.total += e.minutes;
      perDay.set(day, (perDay.get(day) ?? 0) + e.minutes);
      map.set(key, row);
    }
    return { rows: [...map.values()].sort((a, b) => b.total - a.total), perDay };
  }, [sheet, many]);

  const remove = async (e: TimeEntry) => {
    setError(undefined);
    try {
      await api(`/api/v1/time-entries/${e.id}`, { method: "DELETE" });
      await res.reload();
    } catch (ex) {
      setError(actionError(ex, t("work.error")));
    }
  };
  const dayLabel = (d: string) => new Intl.DateTimeFormat(locale, { weekday: "short", day: "numeric" }).format(new Date(`${d}T00:00:00`));

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.work")}
        title={t("nav.timesheet")}
        description={t("work.time.subtitle")}
        actions={
          allowed && (
            <Button variant="primary" onClick={() => setLogging(true)}>
              <Plus className="size-4" aria-hidden />
              {t("work.time.log")}
            </Button>
          )
        }
      />
      {!allowed ? (
        <Alert tone="info">{t("work.noAccess")}</Alert>
      ) : (
        <>
          {timer.data && (
            <div className="mb-4">
              <RunningTimer
                entry={timer.data}
                onStopped={async () => {
                  await timer.reload();
                  await res.reload();
                }}
              />
            </div>
          )}
          <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2">
              <Button variant="ghost" size="icon" onClick={() => setMonday((m) => addDays(m, -7))} aria-label={t("work.time.prevWeek")}>
                <ChevronLeft className="size-4" aria-hidden />
              </Button>
              <h2 className="min-w-48 text-center text-[15px] font-semibold">
                {formatDate(new Date(`${monday}T00:00:00`))} – {formatDate(new Date(`${addDays(monday, 6)}T00:00:00`))}
              </h2>
              <Button variant="ghost" size="icon" onClick={() => setMonday((m) => addDays(m, 7))} aria-label={t("work.time.nextWeek")}>
                <ChevronRight className="size-4" aria-hidden />
              </Button>
              {monday !== weekStart(today) && (
                <Button size="sm" onClick={() => setMonday(weekStart(today))}>
                  {t("work.time.thisWeek")}
                </Button>
              )}
            </div>
            {sheet?.can_view_others && (
              <Select aria-label={t("work.time.whose")} value={user} onChange={(e) => setUser(e.target.value)} className="h-8 w-56 text-[13px]">
                <option value="me">{t("work.time.mine")}</option>
                <option value="all">{t("work.time.everyone")}</option>
                {members.map((m) => (
                  <option key={m.user_id} value={m.user_id}>
                    {m.display_name || m.full_name}
                  </option>
                ))}
              </Select>
            )}
          </div>
          {(error || res.error) && (
            <div className="mb-3">
              <Alert tone="danger">{error ?? toFormErrors(res.error).form}</Alert>
            </div>
          )}
          {!sheet ? (
            <Card>
              <SkeletonRows rows={5} />
            </Card>
          ) : sheet.data.length === 0 ? (
            <Card>
              <EmptyState
                icon={Hourglass}
                title={t("work.time.empty")}
                description={t("work.time.emptyHint")}
                action={
                  <Button variant="primary" onClick={() => setLogging(true)}>
                    <Plus className="size-4" aria-hidden />
                    {t("work.time.log")}
                  </Button>
                }
              />
            </Card>
          ) : (
            <>
              <Card className="mb-5 overflow-x-auto">
                <table className="w-full min-w-[720px] text-[13px]">
                  <caption className="sr-only">{t("nav.timesheet")}</caption>
                  <thead>
                    <tr className="border-b border-border bg-surface-sunken/50 text-[11.5px] tracking-wide text-ink-subtle uppercase">
                      <th scope="col" className="px-4 py-2.5 text-left font-medium">
                        {t("work.time.task")}
                      </th>
                      {days.map((d) => (
                        <th key={d} scope="col" className={cn("w-[72px] px-2 py-2.5 text-right font-medium", d === today && "text-accent")}>
                          {dayLabel(d)}
                        </th>
                      ))}
                      <th scope="col" className="w-24 px-4 py-2.5 text-right font-medium">
                        {t("work.time.total")}
                      </th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-border">
                    {rows.map((r) => (
                      <tr key={r.key}>
                        <th scope="row" className="max-w-0 px-4 py-2.5 text-left font-normal">
                          <Link href={`/work/task?id=${r.taskId}`} className="flex items-center gap-2 hover:underline">
                            <span className="size-2 shrink-0 rounded-full" style={{ backgroundColor: r.color ?? "var(--ink-subtle)" }} aria-hidden />
                            {r.taskKey && <span className="shrink-0 font-mono text-[11.5px] text-ink-subtle">{r.taskKey}</span>}
                            <span className="truncate">{r.label}</span>
                          </Link>
                        </th>
                        {days.map((d) => (
                          <td key={d} className={cn("px-2 py-2.5 text-right font-mono tabular-nums", !r.days.get(d) && "text-ink-subtle/50")}>
                            {r.days.get(d) ? formatMinutes(r.days.get(d)!) : "·"}
                          </td>
                        ))}
                        <td className="px-4 py-2.5 text-right font-mono font-medium whitespace-nowrap tabular-nums">{formatMinutes(r.total)}</td>
                      </tr>
                    ))}
                  </tbody>
                  <tfoot>
                    <tr className="border-t-2 border-border bg-surface-sunken/40 font-medium">
                      <th scope="row" className="px-4 py-2.5 text-left">
                        {t("work.time.total")}
                      </th>
                      {days.map((d) => (
                        <td key={d} className="px-2 py-2.5 text-right font-mono tabular-nums">
                          {perDay.get(d) ? formatMinutes(perDay.get(d)!) : "—"}
                        </td>
                      ))}
                      <td className="px-4 py-2.5 text-right font-mono text-[14px] whitespace-nowrap tabular-nums">{formatMinutes(sheet.total_minutes)}</td>
                    </tr>
                  </tfoot>
                </table>
              </Card>
              <Card className="overflow-hidden">
                <h2 className="border-b border-border px-5 py-3 text-[15px] font-semibold">{t("work.time.entries")}</h2>
                <ul className="divide-y divide-border">
                  {sheet.data.map((e) => (
                    <li key={e.id} className="flex items-start gap-3 px-5 py-3">
                      <div className="min-w-0 flex-1">
                        <Link href={`/work/task?id=${e.task_id}`} className="block truncate text-[13.5px] font-medium hover:underline">
                          {e.task_key && <span className="mr-1.5 font-mono text-[12px] font-normal text-ink-subtle">{e.task_key}</span>}
                          {e.task_title}
                        </Link>
                        <p className="truncate text-[12.5px] text-ink-subtle">
                          {[many && e.user_name, formatDateTime(new Date(e.started_at)), e.note].filter(Boolean).join(" · ")}
                        </p>
                      </div>
                      <span className={cn("font-mono text-[13px] tabular-nums", e.running && "text-accent")}>{e.running ? t("work.time.runningShort") : formatMinutes(e.minutes)}</span>
                      {e.can_edit && !e.running && (
                        <Button variant="ghost" size="icon" className="-my-1 size-7" onClick={() => void remove(e)} aria-label={t("common.delete")}>
                          <X className="size-3.5" aria-hidden />
                        </Button>
                      )}
                    </li>
                  ))}
                </ul>
              </Card>
            </>
          )}
        </>
      )}
      <LogTimeDialog open={logging} onClose={() => setLogging(false)} onLogged={() => void res.reload()} />
    </>
  );
}
