"use client";

import { useCallback, useMemo, useState } from "react";
import Link from "next/link";
import { ChevronLeft, ChevronRight, Plus } from "lucide-react";

import { useMembers } from "@/components/crm/hooks";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { PageHeader } from "@/components/ui/page";
import { Tabs } from "@/components/ui/tabs";
import { useProjectOptions } from "@/components/work/hooks";
import { TaskSheet } from "@/components/work/task-sheet";
import type { Task, TaskPage } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { isoDate } from "@/lib/sales";
import { monthGrid, weekDays, weekStart } from "@/lib/work";
import { useResource } from "@/lib/use-resource";

type Who = "me" | "all";

const chip: Record<string, string> = {
  todo: "border-l-ink-subtle",
  in_progress: "border-l-info",
  review: "border-l-warning",
  done: "border-l-success opacity-60 line-through",
};

export default function WorkCalendarPage() {
  const { t, locale, formatDate } = useI18n();
  const { api, active, can } = useCompany();
  const allowed = can("work.tasks.view");
  const projects = useProjectOptions();
  const { members } = useMembers();
  const today = isoDate(new Date());
  const [cursor, setCursor] = useState(() => {
    const d = new Date();
    return { y: d.getFullYear(), m: d.getMonth() };
  });
  const [who, setWho] = useState<Who>("me");
  const [creating, setCreating] = useState<string | null>(null);
  const grid = useMemo(() => monthGrid(cursor.y, cursor.m), [cursor]);
  const from = grid[0]!;
  const to = grid[grid.length - 1]!;
  const fetcher = useCallback(
    () => api<TaskPage>(`/api/v1/tasks${query({ from, to, status: "all", assignee: who === "me" ? "me" : undefined, per_page: 200 })}`),
    [api, from, to, who],
  );
  const res = useResource(active && allowed ? fetcher : null);
  const byDay = useMemo(() => {
    const m = new Map<string, Task[]>();
    for (const x of res.data?.data ?? []) {
      if (!x.due_date) continue;
      const list = m.get(x.due_date) ?? [];
      list.push(x);
      m.set(x.due_date, list);
    }
    return m;
  }, [res.data]);
  const title = new Intl.DateTimeFormat(locale, { month: "long", year: "numeric" }).format(new Date(cursor.y, cursor.m, 1));
  const shift = (n: number) => setCursor((c) => {
    const d = new Date(c.y, c.m + n, 1);
    return { y: d.getFullYear(), m: d.getMonth() };
  });
  const dayNames = weekDays(weekStart(today)).map((d) => new Intl.DateTimeFormat(locale, { weekday: "short" }).format(new Date(`${d}T00:00:00`)));
  const inMonth = (d: string) => Number(d.slice(5, 7)) - 1 === cursor.m;
  const agenda = grid.filter((d) => inMonth(d) && byDay.has(d));
  const canCreate = can("work.tasks.create");

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.work")}
        title={t("nav.workCalendar")}
        description={t("work.calendar.subtitle")}
        actions={
          allowed &&
          canCreate && (
            <Button variant="primary" onClick={() => setCreating(today)}>
              <Plus className="size-4" aria-hidden />
              {t("work.task.new")}
            </Button>
          )
        }
      />
      {!allowed ? (
        <Alert tone="info">{t("work.noAccess")}</Alert>
      ) : (
        <>
          <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2">
              <Button variant="ghost" size="icon" onClick={() => shift(-1)} aria-label={t("work.calendar.prev")}>
                <ChevronLeft className="size-4" aria-hidden />
              </Button>
              <h2 className="min-w-40 text-center text-[16px] font-semibold capitalize">{title}</h2>
              <Button variant="ghost" size="icon" onClick={() => shift(1)} aria-label={t("work.calendar.next")}>
                <ChevronRight className="size-4" aria-hidden />
              </Button>
              <Button
                size="sm"
                onClick={() => {
                  const d = new Date();
                  setCursor({ y: d.getFullYear(), m: d.getMonth() });
                }}
              >
                {t("work.calendar.today")}
              </Button>
            </div>
            <Tabs<Who>
              value={who}
              onChange={setWho}
              label={t("work.tasks.whose")}
              items={[
                { key: "me", label: t("work.tasks.mine") },
                { key: "all", label: t("work.tasks.everyone") },
              ]}
            />
          </div>
          {res.error && (
            <div className="mb-3">
              <Alert tone="danger">{toFormErrors(res.error).form}</Alert>
            </div>
          )}
          {/* Month grid (tablet and up) */}
          <Card className={cn("hidden overflow-hidden sm:block", res.loading && "opacity-70")}>
            <div className="grid grid-cols-7 border-b border-border bg-surface-sunken/50">
              {dayNames.map((n) => (
                <div key={n} className="px-2 py-2 text-[11.5px] font-medium tracking-wide text-ink-subtle uppercase">
                  {n}
                </div>
              ))}
            </div>
            <div className="grid grid-cols-7">
              {grid.map((d, i) => {
                const items = byDay.get(d) ?? [];
                const weekend = i % 7 >= 5;
                return (
                  <div
                    key={d}
                    className={cn(
                      "group relative min-h-28 border-r border-b border-border p-1.5 last:border-r-0 [&:nth-child(7n)]:border-r-0",
                      !inMonth(d) && "bg-surface-sunken/40 text-ink-subtle",
                      weekend && inMonth(d) && "bg-surface-sunken/20",
                    )}
                  >
                    <div className="mb-1 flex items-center justify-between">
                      <span className={cn("grid size-6 place-items-center rounded-full font-mono text-[12px] tabular-nums", d === today && "bg-accent font-semibold text-accent-ink")}>{Number(d.slice(8))}</span>
                      {canCreate && (
                        <button
                          type="button"
                          onClick={() => setCreating(d)}
                          className="grid size-6 place-items-center rounded text-ink-subtle opacity-0 group-hover:opacity-100 hover:bg-surface-sunken hover:text-ink focus-visible:opacity-100"
                          aria-label={t("work.calendar.addOn", { date: formatDate(new Date(`${d}T00:00:00`)) })}
                        >
                          <Plus className="size-3.5" aria-hidden />
                        </button>
                      )}
                    </div>
                    <ul className="flex flex-col gap-1">
                      {items.slice(0, 4).map((x) => (
                        <li key={x.id}>
                          <Link
                            href={`/work/task?id=${x.id}`}
                            className={cn("block truncate rounded-sm border-l-2 bg-surface-raised px-1.5 py-0.5 text-[12px] shadow-card hover:bg-surface-sunken", chip[x.status], x.status !== "done" && d < today && "text-danger")}
                            title={`${x.key ?? ""} ${x.title}`}
                          >
                            {x.project_color && <span className="mr-1 inline-block size-1.5 rounded-full align-middle" style={{ backgroundColor: x.project_color }} aria-hidden />}
                            {x.title}
                          </Link>
                        </li>
                      ))}
                      {items.length > 4 && <li className="px-1.5 text-[11.5px] text-ink-subtle">{t("work.calendar.more", { n: items.length - 4 })}</li>}
                    </ul>
                  </div>
                );
              })}
            </div>
          </Card>
          {/* Agenda (phones) */}
          <Card className="overflow-hidden sm:hidden">
            {agenda.length === 0 ? (
              <p className="px-4 py-8 text-center text-[13px] text-ink-subtle">{t("work.calendar.nothing")}</p>
            ) : (
              <ol className="divide-y divide-border">
                {agenda.map((d) => (
                  <li key={d} className="px-4 py-3">
                    <p className={cn("mb-1.5 text-[12.5px] font-semibold", d === today ? "text-accent" : "text-ink-muted")}>{formatDate(new Date(`${d}T00:00:00`))}</p>
                    <ul className="flex flex-col gap-1">
                      {(byDay.get(d) ?? []).map((x) => (
                        <li key={x.id}>
                          <Link href={`/work/task?id=${x.id}`} className={cn("block truncate rounded-sm border-l-2 bg-surface-raised px-2 py-1 text-[13.5px]", chip[x.status])}>
                            {x.key && <span className="mr-1.5 font-mono text-[11.5px] text-ink-subtle">{x.key}</span>}
                            {x.title}
                          </Link>
                        </li>
                      ))}
                    </ul>
                  </li>
                ))}
              </ol>
            )}
          </Card>
        </>
      )}
      <TaskSheet
        open={!!creating}
        task={null}
        preset={creating ? { due_date: creating } : undefined}
        projects={projects}
        members={members}
        onClose={() => setCreating(null)}
        onSaved={() => void res.reload()}
      />
    </>
  );
}
