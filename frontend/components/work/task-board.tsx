"use client";

import { useCallback, useState, type DragEvent } from "react";
import Link from "next/link";
import { ArrowRightLeft, Plus } from "lucide-react";

import { MemberAvatar } from "@/components/org/member-avatar";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert } from "@/components/ui/field";
import type { MovedTask, Task, TaskBoard as Board, TaskStatus } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { actionError, toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { afterIdFor } from "@/lib/sales";
import { TASK_STATUSES } from "@/lib/work";
import { useResource } from "@/lib/use-resource";

import { TaskMeta } from "./task-card";

type Drop = { status: TaskStatus; index: number };

/**
 * Four-column task board. Cards move by drag-and-drop or, for keyboard and
 * touch, through the move dialog. Give it a changing `key` to reload it.
 */
export function TaskBoard({
  projectId,
  assignee,
  q,
  showProject,
  onAdd,
  onChanged,
}: {
  projectId?: string;
  assignee?: string;
  q?: string;
  showProject: boolean;
  onAdd?: (status: TaskStatus) => void;
  onChanged?: (notice?: string) => void;
}) {
  const { t } = useI18n();
  const { api, active } = useCompany();
  const fetcher = useCallback(
    () => api<Board>(`/api/v1/tasks/board${query({ project_id: projectId, assignee, q })}`),
    [api, projectId, assignee, q],
  );
  const board = useResource(active ? fetcher : null);
  const [dragging, setDragging] = useState<Task | null>(null);
  const [drop, setDrop] = useState<Drop | null>(null);
  const [moving, setMoving] = useState<Task | null>(null);
  const [error, setError] = useState<string>();
  const b = board.data;

  const move = async (task: Task, status: TaskStatus, index: number) => {
    if (!b) return;
    const col = b.columns.find((c) => c.status === status);
    if (!col) return;
    const ids = col.items.filter((x) => x.id !== task.id).map((x) => x.id);
    const after = afterIdFor(ids, index);
    if (status === task.status) {
      const cur = col.items.findIndex((x) => x.id === task.id);
      if (afterIdFor(ids, cur) === after) return;
    }
    setError(undefined);
    board.setData(
      (prev) =>
        prev && {
          ...prev,
          columns: prev.columns.map((c) => {
            const items = c.items.filter((x) => x.id !== task.id);
            if (c.status === status) items.splice(Math.min(index, items.length), 0, { ...task, status });
            return { ...c, items };
          }),
        },
    );
    try {
      const moved = await api<MovedTask>(`/api/v1/tasks/${task.id}/move`, { method: "POST", body: { version: task.version, status, after_id: after } });
      onChanged?.(moved.next_task_id ? t("work.task.nextCreated") : undefined);
    } catch (ex) {
      setError(actionError(ex, t("work.board.moveFailed")));
    } finally {
      await board.reload();
    }
  };

  const onCardOver = (e: DragEvent, status: TaskStatus, index: number) => {
    if (!dragging) return;
    e.preventDefault();
    e.stopPropagation();
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setDrop({ status, index: index + (e.clientY > r.top + r.height / 2 ? 1 : 0) });
  };

  if (board.error) return <Alert tone="danger">{toFormErrors(board.error).form}</Alert>;
  if (!b)
    return (
      <div className="flex gap-3 overflow-hidden">
        {TASK_STATUSES.map((s) => (
          <div key={s} className="h-72 w-72 shrink-0 animate-pulse rounded-lg bg-surface-sunken" />
        ))}
      </div>
    );

  return (
    <>
      {error && (
        <div className="mb-3">
          <Alert tone="danger">{error}</Alert>
        </div>
      )}
      <div className="-mx-4 flex snap-x snap-mandatory gap-3 overflow-x-auto px-4 pb-4 sm:-mx-6 sm:px-6 lg:snap-none" role="list" aria-label={t("work.board.label")}>
        {b.columns.map((col) => {
          const visible = dragging ? col.items.filter((x) => x.id !== dragging.id) : col.items;
          return (
            <section
              key={col.status}
              role="listitem"
              aria-label={t(`work.status.${col.status}`)}
              onDragOver={(e) => {
                if (!dragging) return;
                e.preventDefault();
                if (!drop || drop.status !== col.status) setDrop({ status: col.status, index: visible.length });
              }}
              onDrop={(e) => {
                e.preventDefault();
                const d = drop;
                const o = dragging;
                setDragging(null);
                setDrop(null);
                if (o && d) void move(o, d.status, d.index);
              }}
              className={cn(
                "flex max-h-[calc(100dvh-16rem)] min-h-64 w-[82vw] shrink-0 snap-start flex-col rounded-lg border border-border bg-surface-sunken/50 sm:w-72 lg:w-auto lg:min-w-60 lg:flex-1",
                drop?.status === col.status && "border-accent/50 bg-accent-soft/30",
              )}
            >
              <header className="flex items-center justify-between gap-2 border-b border-border px-3 py-2.5">
                <div className="flex items-center gap-2">
                  <h2 className="text-[13.5px] font-semibold">{t(`work.status.${col.status}`)}</h2>
                  <span className="rounded-sm bg-surface-raised px-1.5 font-mono text-[11px] text-ink-muted tabular-nums">{col.count}</span>
                  {col.status === "done" && <span className="text-[11.5px] text-ink-subtle">{t("work.board.last14")}</span>}
                </div>
                {b.can_create && onAdd && col.status !== "done" && (
                  <Button variant="ghost" size="icon" className="size-7" onClick={() => onAdd(col.status)} aria-label={t("work.board.addTo", { status: t(`work.status.${col.status}`) })}>
                    <Plus className="size-4" aria-hidden />
                  </Button>
                )}
              </header>
              <ol className="flex flex-1 flex-col gap-2 overflow-y-auto p-2">
                {visible.map((task, i) => (
                  <li key={task.id} onDragOver={(e) => onCardOver(e, col.status, i)}>
                    {drop?.status === col.status && drop.index === i && dragging && <DropMarker />}
                    <Card
                      task={task}
                      showProject={showProject}
                      onDragStart={() => setDragging(task)}
                      onDragEnd={() => {
                        setDragging(null);
                        setDrop(null);
                      }}
                      onMove={() => setMoving(task)}
                    />
                  </li>
                ))}
                {drop?.status === col.status && drop.index >= visible.length && dragging && <DropMarker />}
                {visible.length === 0 && !dragging && <li className="py-6 text-center text-[12.5px] text-ink-subtle">{t("work.board.emptyColumn")}</li>}
              </ol>
            </section>
          );
        })}
      </div>
      <Dialog open={!!moving} onClose={() => setMoving(null)} title={t("work.board.moveTitle")} description={moving?.title}>
        <div className="flex flex-col gap-1.5" role="radiogroup" aria-label={t("work.field.status")}>
          {TASK_STATUSES.map((s) => (
            <button
              key={s}
              type="button"
              role="radio"
              aria-checked={moving?.status === s}
              disabled={moving?.status === s}
              onClick={() => {
                const m = moving;
                setMoving(null);
                if (m) void move(m, s, 0);
              }}
              className="rounded-md border border-border px-3 py-2.5 text-left text-[13.5px] hover:border-border-strong disabled:cursor-default disabled:border-accent/50 disabled:bg-accent-soft/40"
            >
              {t(`work.status.${s}`)}
            </button>
          ))}
        </div>
      </Dialog>
    </>
  );
}

function DropMarker() {
  return <div className="mb-2 h-0.5 rounded-full bg-accent" aria-hidden />;
}

function Card({ task, showProject, onDragStart, onDragEnd, onMove }: { task: Task; showProject: boolean; onDragStart: () => void; onDragEnd: () => void; onMove: () => void }) {
  const { t } = useI18n();
  return (
    <article
      draggable={task.can_edit}
      onDragStart={(e) => {
        e.dataTransfer.effectAllowed = "move";
        e.dataTransfer.setData("text/plain", task.id);
        onDragStart();
      }}
      onDragEnd={onDragEnd}
      className={cn(
        "group relative rounded-md border border-border bg-surface-raised p-3 shadow-card transition-shadow hover:border-border-strong",
        task.can_edit && "cursor-grab active:cursor-grabbing",
      )}
    >
      {task.project_color && showProject && <span className="absolute inset-y-2 left-0 w-0.5 rounded-full" style={{ backgroundColor: task.project_color }} aria-hidden />}
      {task.key && <p className="mb-0.5 font-mono text-[11.5px] text-ink-subtle">{task.key}</p>}
      <Link href={`/work/task?id=${task.id}`} className={cn("block pr-6 text-[13.5px] leading-5 font-medium after:absolute after:inset-0 focus-visible:outline-none", task.status === "done" && "text-ink-muted")}>
        {task.title}
      </Link>
      <div className="mt-2 flex items-end justify-between gap-2">
        <TaskMeta task={task} showProject={showProject} />
        {task.assignee_name && <MemberAvatar name={task.assignee_name} seed={task.assignee_user_id ?? task.assignee_name} size="sm" />}
      </div>
      {task.can_edit && (
        <Button
          variant="ghost"
          size="icon"
          onClick={onMove}
          className="absolute top-1.5 right-1.5 z-10 size-7 opacity-100 focus-visible:opacity-100 lg:opacity-0 lg:group-hover:opacity-100"
          aria-label={t("work.board.moveCard", { title: task.title })}
        >
          <ArrowRightLeft className="size-3.5" aria-hidden />
        </Button>
      )}
    </article>
  );
}
