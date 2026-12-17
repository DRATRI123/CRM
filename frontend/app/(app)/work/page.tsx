"use client";

import { useCallback, useState } from "react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { AlarmClock, CalendarClock, CheckCircle2, ChevronRight, FolderKanban, Hourglass, ListChecks, Plus, type LucideIcon } from "lucide-react";

import { useMembers } from "@/components/crm/hooks";
import { Badge } from "@/components/ui/badge";
import { Button, buttonClass } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { useProjectOptions } from "@/components/work/hooks";
import { TaskSheet } from "@/components/work/task-sheet";
import { RunningTimer } from "@/components/work/timer";
import type { WorkSummary } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { formatMinutes, priorityTone, taskStatusTone } from "@/lib/work";
import { useResource } from "@/lib/use-resource";

function Kpi({ label, value, sub, href, icon: Icon, tone }: { label: string; value: string; sub?: string; href: string; icon: LucideIcon; tone?: "danger" }) {
  return (
    <Link href={href} className="group rounded-lg border border-border bg-surface p-4 shadow-card transition-colors hover:border-border-strong">
      <div className="flex items-center justify-between text-[12px] font-medium tracking-wide text-ink-subtle uppercase">
        {label}
        <Icon className={cn("size-4 text-ink-subtle transition-colors group-hover:text-accent", tone === "danger" && "text-danger")} aria-hidden />
      </div>
      <div className={cn("mt-3 truncate font-mono text-[24px] leading-none font-medium tracking-tight tabular-nums", tone === "danger" && "text-danger")}>{value}</div>
      {sub && <div className="mt-2 truncate text-[12.5px] text-ink-muted">{sub}</div>}
    </Link>
  );
}

export default function MyWorkPage() {
  const { t, formatDate } = useI18n();
  const router = useRouter();
  const { api, active, can } = useCompany();
  const allowed = can("work.tasks.view");
  const fetcher = useCallback(() => api<WorkSummary>("/api/v1/work/summary"), [api]);
  const { data: s, error, loading, reload } = useResource(active && allowed ? fetcher : null);
  const projects = useProjectOptions();
  const { members } = useMembers();
  const [creating, setCreating] = useState(false);
  const canCreate = can("work.tasks.create");

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.work")}
        title={t("nav.myWork")}
        description={t("work.summary.subtitle")}
        actions={
          allowed && (
            <>
              <Link href="/work/tasks" className={buttonClass("secondary")}>
                <ListChecks className="size-4" aria-hidden />
                {t("work.summary.allTasks")}
              </Link>
              {canCreate && (
                <Button variant="primary" onClick={() => setCreating(true)}>
                  <Plus className="size-4" aria-hidden />
                  {t("work.task.new")}
                </Button>
              )}
            </>
          )
        }
      />
      {!allowed ? (
        <Alert tone="info">{t("work.noAccess")}</Alert>
      ) : error ? (
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      ) : loading && !s ? (
        <Card>
          <SkeletonRows rows={5} />
        </Card>
      ) : s ? (
        <>
          {s.running_timer && (
            <div className="mb-5">
              <RunningTimer entry={s.running_timer} onStopped={reload} />
            </div>
          )}
          <div className="mb-6 grid grid-cols-2 gap-3 lg:grid-cols-4">
            <Kpi label={t("work.summary.open")} value={String(s.open_count)} sub={t("work.summary.dueThisWeek", { n: s.due_this_week })} href="/work/tasks" icon={ListChecks} />
            <Kpi
              label={t("work.summary.overdue")}
              value={String(s.overdue_count)}
              sub={t("work.summary.dueToday", { n: s.due_today })}
              href="/work/tasks?due=overdue"
              icon={AlarmClock}
              tone={s.overdue_count > 0 ? "danger" : undefined}
            />
            <Kpi label={t("work.summary.doneThisWeek")} value={String(s.done_this_week)} href="/work/tasks?status=done" icon={CheckCircle2} />
            <Kpi label={t("work.summary.loggedThisWeek")} value={formatMinutes(s.logged_minutes_this_week)} sub={t("work.summary.activeProjects", { n: s.active_projects })} href="/work/time" icon={Hourglass} />
          </div>
          <Card className="overflow-hidden">
            <div className="flex items-center justify-between border-b border-border px-5 py-3.5">
              <h2 className="text-[15px] font-semibold">{t("work.summary.upNext")}</h2>
              <Link href="/work/calendar" className="inline-flex items-center gap-1 text-[13px] text-ink-muted hover:text-ink">
                <CalendarClock className="size-4" aria-hidden />
                {t("nav.workCalendar")}
              </Link>
            </div>
            {s.upcoming.length === 0 ? (
              <EmptyState
                icon={CheckCircle2}
                title={t("work.summary.clear")}
                description={t("work.summary.clearHint")}
                action={
                  can("work.projects.view") && (
                    <Link href="/work/projects" className={buttonClass("secondary")}>
                      <FolderKanban className="size-4" aria-hidden />
                      {t("nav.projects")}
                    </Link>
                  )
                }
              />
            ) : (
              <ul className="divide-y divide-border">
                {s.upcoming.map((u) => {
                  const overdue = !!u.due_date && u.due_date < s.today;
                  return (
                    <li key={u.id} className="relative flex items-center gap-3 px-5 py-3 hover:bg-surface-sunken/60">
                      <span className="size-2.5 shrink-0 rounded-full" style={{ backgroundColor: u.project_color ?? "var(--ink-subtle)" }} aria-hidden />
                      <div className="min-w-0 flex-1">
                        <Link href={`/work/task?id=${u.id}`} className="block truncate text-[14px] font-medium after:absolute after:inset-0">
                          {u.key && <span className="mr-1.5 font-mono text-[12.5px] font-normal text-ink-subtle">{u.key}</span>}
                          {u.title}
                        </Link>
                        <p className="truncate text-[12.5px] text-ink-subtle">{u.project_name ?? t("work.field.personal")}</p>
                      </div>
                      <div className="hidden items-center gap-1.5 sm:flex">
                        <Badge tone={taskStatusTone[u.status]}>{t(`work.status.${u.status}`)}</Badge>
                        {u.priority !== "medium" && <Badge tone={priorityTone[u.priority]}>{t(`work.priority.${u.priority}`)}</Badge>}
                      </div>
                      <span className={cn("shrink-0 text-[12.5px] tabular-nums", overdue ? "font-medium text-danger" : "text-ink-muted")}>
                        {u.due_date ? (u.due_date === s.today ? t("work.summary.today") : formatDate(new Date(`${u.due_date}T00:00:00`))) : t("work.summary.noDue")}
                      </span>
                      <ChevronRight className="size-4 shrink-0 text-ink-subtle" aria-hidden />
                    </li>
                  );
                })}
              </ul>
            )}
          </Card>
        </>
      ) : null}
      <TaskSheet open={creating} task={null} projects={projects} members={members} onClose={() => setCreating(false)} onSaved={(task) => router.push(`/work/task?id=${task.id}`)} />
    </>
  );
}
