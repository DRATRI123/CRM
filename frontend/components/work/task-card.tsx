"use client";

import type { ReactNode } from "react";

import Link from "next/link";
import { CalendarClock, CheckSquare, Lock, MessageSquare, Repeat } from "lucide-react";

import { MemberAvatar } from "@/components/org/member-avatar";
import { Badge } from "@/components/ui/badge";
import type { Task } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useI18n } from "@/lib/i18n";
import { isPast } from "@/lib/sales";
import { formatMinutes, priorityTone, taskStatusTone } from "@/lib/work";

/** Small facts about a task shown on cards and rows. */
export function TaskMeta({ task, showProject = true }: { task: Task; showProject?: boolean }) {
  const { t } = useI18n();
  const overdue = task.status !== "done" && isPast(task.due_date);
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      {task.priority !== "medium" && <Badge tone={priorityTone[task.priority]}>{t(`work.priority.${task.priority}`)}</Badge>}
      {task.blocked && task.status !== "done" && (
        <Badge tone="warning" title={t("work.task.blockedHint")}>
          <Lock className="size-3" aria-hidden />
          {t("work.task.blocked")}
        </Badge>
      )}
      {task.due_date && (
        <Badge tone={overdue ? "danger" : "neutral"} title={t("work.field.due")}>
          <CalendarClock className="size-3" aria-hidden />
          {task.due_date.slice(5)}
        </Badge>
      )}
      {task.recurrence && (
        <span className="text-ink-subtle" title={t(`work.repeat.${task.recurrence.freq}`)}>
          <Repeat className="size-3.5" aria-label={t(`work.repeat.${task.recurrence.freq}`)} />
        </span>
      )}
      {task.checklist_total > 0 && (
        <span className={cn("inline-flex items-center gap-1 font-mono text-[11.5px] tabular-nums", task.checklist_done === task.checklist_total ? "text-success" : "text-ink-subtle")}>
          <CheckSquare className="size-3.5" aria-hidden />
          {task.checklist_done}/{task.checklist_total}
        </span>
      )}
      {task.comment_count > 0 && (
        <span className="inline-flex items-center gap-1 font-mono text-[11.5px] text-ink-subtle tabular-nums">
          <MessageSquare className="size-3.5" aria-hidden />
          {task.comment_count}
        </span>
      )}
      {task.logged_minutes > 0 && <span className="font-mono text-[11.5px] text-ink-subtle tabular-nums">{formatMinutes(task.logged_minutes)}</span>}
      {showProject && task.project_name && (
        <span className="inline-flex max-w-40 items-center gap-1 truncate text-[11.5px] text-ink-subtle">
          <span className="size-2 shrink-0 rounded-full" style={{ backgroundColor: task.project_color ?? undefined }} aria-hidden />
          {task.project_name}
        </span>
      )}
    </div>
  );
}

/** A task as a row in a list. */
export function TaskRow({ task, showProject = true, extra }: { task: Task; showProject?: boolean; extra?: ReactNode }) {
  const { t } = useI18n();
  return (
    <li className="relative flex items-start gap-3 px-4 py-3 hover:bg-surface-sunken/60 sm:px-5">
      <Badge tone={taskStatusTone[task.status]} className="mt-0.5 shrink-0">
        {t(`work.status.${task.status}`)}
      </Badge>
      <div className="min-w-0 flex-1">
        <Link href={`/work/task?id=${task.id}`} className={cn("block text-[14px] leading-5 font-medium after:absolute after:inset-0", task.status === "done" && "text-ink-muted line-through decoration-ink-subtle/60")}>
          {task.key && <span className="mr-1.5 font-mono text-[12.5px] font-normal text-ink-subtle no-underline">{task.key}</span>}
          {task.title}
        </Link>
        <div className="mt-1.5">
          <TaskMeta task={task} showProject={showProject} />
        </div>
        {extra}
      </div>
      {task.assignee_name ? (
        <MemberAvatar name={task.assignee_name} seed={task.assignee_user_id ?? task.assignee_name} size="sm" />
      ) : (
        <span className="text-[12px] text-ink-subtle">{t("work.task.unassigned")}</span>
      )}
    </li>
  );
}
