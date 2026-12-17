"use client";

import { useEffect, useMemo, useRef } from "react";
import Link from "next/link";
import { Diamond } from "lucide-react";

import type { Timeline } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useI18n } from "@/lib/i18n";
import { isoDate } from "@/lib/sales";
import { addDays, daysBetween, ganttBar, ganttRange } from "@/lib/work";

const DAY = 28;
const ROW = 36;
const HEAD = 44;

const barTone: Record<string, string> = {
  todo: "bg-ink-subtle/35 border-ink-subtle/50",
  in_progress: "bg-info/70 border-info",
  review: "bg-warning/70 border-warning",
  done: "bg-success/70 border-success",
};

/**
 * A Gantt chart of a project's dated tasks: bars from start to due, finish-to-start
 * dependency arrows, milestone diamonds and a today line. Undated tasks are listed
 * below so nothing silently disappears.
 */
export function Gantt({ data }: { data: Timeline }) {
  const { t, formatDate } = useI18n();
  const today = isoDate(new Date());
  const scroller = useRef<HTMLDivElement>(null);

  const dated = useMemo(() => data.tasks.filter((x) => x.start_date || x.due_date), [data.tasks]);
  const undated = data.tasks.filter((x) => !x.start_date && !x.due_date);
  const range = useMemo(() => ganttRange(dated, data.milestones.map((m) => m.due_date), today), [dated, data.milestones, today]);
  const days = daysBetween(range.from, range.to) + 1;
  const width = days * DAY;
  const bars = useMemo(() => new Map(dated.map((x, i) => [x.id, { ...ganttBar(x, range.from, DAY), row: i }])), [dated, range.from]);

  useEffect(() => {
    const el = scroller.current;
    if (el) el.scrollLeft = Math.max(0, daysBetween(range.from, today) * DAY - 3 * DAY);
  }, [range.from, today]);

  const weeks = Array.from({ length: Math.ceil(days / 7) }, (_, i) => addDays(range.from, i * 7));
  const height = HEAD + Math.max(dated.length, 1) * ROW;
  const todayX = daysBetween(range.from, today) * DAY + DAY / 2;

  return (
    <div className="overflow-hidden rounded-lg border border-border bg-surface-raised">
      <div className="flex">
        {/* Task names */}
        <div className="w-40 shrink-0 border-r border-border sm:w-56">
          <div className="flex items-end border-b border-border px-3 text-[12px] font-medium text-ink-subtle" style={{ height: HEAD }}>
            <span className="pb-2">{t("work.timeline.task")}</span>
          </div>
          {dated.map((x) => (
            <div key={x.id} className="flex items-center gap-2 border-b border-border/60 px-3" style={{ height: ROW }}>
              <span className="shrink-0 font-mono text-[11px] text-ink-subtle">{x.key}</span>
              <Link href={`/work/task?id=${x.id}`} className={cn("truncate text-[13px] hover:underline", x.status === "done" && "text-ink-muted line-through")}>
                {x.title}
              </Link>
            </div>
          ))}
          {dated.length === 0 && (
            <div className="px-3 py-2 text-[12.5px] text-ink-subtle" style={{ height: ROW }}>
              {t("work.timeline.noDated")}
            </div>
          )}
        </div>
        {/* Grid */}
        <div ref={scroller} className="relative flex-1 overflow-x-auto">
          <div className="relative" style={{ width, height }}>
            {/* Week header and weekend shading */}
            {weeks.map((w, i) => (
              <div key={w} className="absolute top-0 border-l border-border/70" style={{ left: i * 7 * DAY, width: 7 * DAY, height }}>
                <div className="truncate px-1.5 pt-1.5 text-[11.5px] font-medium text-ink-muted">{formatDate(new Date(`${w}T00:00:00`))}</div>
                <div className="absolute flex" style={{ top: 24, left: 0 }}>
                  {Array.from({ length: 7 }, (_, d) => (
                    <div key={d} className="text-center font-mono text-[10px] text-ink-subtle" style={{ width: DAY }}>
                      {addDays(w, d).slice(8)}
                    </div>
                  ))}
                </div>
                <div className="absolute bg-surface-sunken/60" style={{ left: 5 * DAY, width: 2 * DAY, top: HEAD, bottom: 0 }} aria-hidden />
              </div>
            ))}
            <div className="absolute inset-x-0 border-b border-border" style={{ top: HEAD - 1 }} aria-hidden />
            {/* Row lines */}
            {dated.map((x, i) => (
              <div key={x.id} className="absolute inset-x-0 border-b border-border/60" style={{ top: HEAD + (i + 1) * ROW - 1 }} aria-hidden />
            ))}
            {/* Today */}
            {todayX >= 0 && todayX <= width && (
              <div className="absolute z-10 w-px bg-danger" style={{ left: todayX, top: HEAD - 6, bottom: 0 }} aria-label={t("work.timeline.today")}>
                <span className="absolute -top-1 -left-1 size-2 rounded-full bg-danger" />
              </div>
            )}
            {/* Milestones */}
            {data.milestones.map((m) => (
              <div
                key={m.id}
                className="absolute z-10 flex -translate-x-1/2 flex-col items-center"
                style={{ left: daysBetween(range.from, m.due_date) * DAY + DAY / 2, top: HEAD - 14 }}
                title={`${m.name} · ${m.due_date}`}
              >
                <Diamond className={cn("size-3.5", m.completed_at ? "fill-success text-success" : "fill-accent text-accent")} aria-label={m.name} />
                <div className="w-px bg-accent/40" style={{ height: Math.max(dated.length, 1) * ROW + 6 }} aria-hidden />
              </div>
            ))}
            {/* Dependency arrows */}
            <svg className="pointer-events-none absolute inset-0 z-20" width={width} height={height} aria-hidden>
              <defs>
                <marker id="gantt-arrow" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="6" markerHeight="6" orient="auto">
                  <path d="M0,0 L8,4 L0,8 z" className="fill-ink-muted" />
                </marker>
              </defs>
              {data.dependencies.map((d) => {
                const from = bars.get(d.depends_on_id);
                const to = bars.get(d.task_id);
                if (!from || !to) return null;
                const x1 = from.left + from.width;
                const y1 = HEAD + from.row * ROW + ROW / 2;
                const x2 = to.left;
                const y2 = HEAD + to.row * ROW + ROW / 2;
                const mid = Math.max(x1 + 8, Math.min(x2 - 8, x1 + 14));
                const late = x2 < x1;
                return (
                  <path
                    key={`${d.depends_on_id}-${d.task_id}`}
                    d={`M${x1},${y1} H${mid} V${y2} H${x2 - 1}`}
                    fill="none"
                    strokeWidth={1.25}
                    className={late ? "stroke-danger" : "stroke-ink-muted"}
                    strokeDasharray={late ? "3 3" : undefined}
                    markerEnd="url(#gantt-arrow)"
                  />
                );
              })}
            </svg>
            {/* Bars */}
            {dated.map((x, i) => {
              const b = bars.get(x.id)!;
              return (
                <Link
                  key={x.id}
                  href={`/work/task?id=${x.id}`}
                  className={cn("absolute z-10 flex items-center overflow-hidden rounded border px-1.5 text-[11.5px] font-medium whitespace-nowrap text-ink shadow-card hover:brightness-105", barTone[x.status])}
                  style={{ left: b.left + 2, width: Math.max(b.width - 4, 8), top: HEAD + i * ROW + 7, height: ROW - 14 }}
                  title={`${x.key} ${x.title} · ${b.start} → ${b.end}${x.assignee_name ? ` · ${x.assignee_name}` : ""}`}
                >
                  {b.width > 60 && <span className="truncate">{x.assignee_name ?? ""}</span>}
                </Link>
              );
            })}
          </div>
        </div>
      </div>
      {undated.length > 0 && (
        <div className="border-t border-border px-4 py-3">
          <p className="mb-2 text-[12px] font-medium text-ink-subtle">{t("work.timeline.undated", { count: undated.length })}</p>
          <ul className="flex flex-wrap gap-x-4 gap-y-1">
            {undated.map((x) => (
              <li key={x.id} className="text-[13px]">
                <span className="mr-1 font-mono text-[11.5px] text-ink-subtle">{x.key}</span>
                <Link href={`/work/task?id=${x.id}`} className="hover:underline">
                  {x.title}
                </Link>
              </li>
            ))}
          </ul>
        </div>
      )}
      <div className="flex flex-wrap items-center gap-4 border-t border-border px-4 py-2.5 text-[11.5px] text-ink-subtle">
        {(["todo", "in_progress", "review", "done"] as const).map((s) => (
          <span key={s} className="inline-flex items-center gap-1.5">
            <span className={cn("size-2.5 rounded-sm border", barTone[s])} aria-hidden />
            {t(`work.status.${s}`)}
          </span>
        ))}
        <span className="inline-flex items-center gap-1.5">
          <Diamond className="size-3 fill-accent text-accent" aria-hidden />
          {t("work.timeline.milestone")}
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="h-px w-4 border-t border-dashed border-danger" aria-hidden />
          {t("work.timeline.lateDependency")}
        </span>
      </div>
    </div>
  );
}
