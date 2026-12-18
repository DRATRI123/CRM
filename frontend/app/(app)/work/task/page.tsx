"use client";

import { Suspense, useCallback, useState, type FormEvent } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowLeft, Check, Hand, Link2, Lock, Pencil, Plus, Repeat, Trash2, X } from "lucide-react";

import { CustomFieldsCard } from "@/components/custom/entity-fields";
import { useMembers } from "@/components/crm/hooks";
import { MemberAvatar } from "@/components/org/member-avatar";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { useProjectOptions, useRunningTimer } from "@/components/work/hooks";
import { TaskSheet } from "@/components/work/task-sheet";
import { LogTimeDialog } from "@/components/work/log-time-dialog";
import { TimerButton } from "@/components/work/timer";
import type { ChecklistItem, Task, TaskDetail, TaskLink, TaskPage, TaskSaved, TaskStatus, TimeEntry } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { actionError, toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { isPast } from "@/lib/sales";
import { formatMinutes, priorityTone, progress, TASK_STATUSES, taskStatusTone } from "@/lib/work";
import { useResource } from "@/lib/use-resource";
import { isQueued } from "@/lib/offline/engine";

function TaskView({ id }: { id: string }) {
  const { t, formatDate, formatDateTime, formatRelative } = useI18n();
  const router = useRouter();
  const { me } = useAuth();
  const { api, active, can } = useCompany();
  const myId = me?.user.id ?? "";
  const fetcher = useCallback(() => api<TaskDetail>(`/api/v1/tasks/${id}`), [api, id]);
  const res = useResource(active ? fetcher : null);
  const timer = useRunningTimer();
  const projects = useProjectOptions();
  const { members } = useMembers();
  const [editing, setEditing] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [linking, setLinking] = useState(false);
  const [logging, setLogging] = useState(false);
  const [error, setError] = useState<string>();
  const [notice, setNotice] = useState<{ text: string; next?: string }>();
  const [busy, setBusy] = useState(false);
  const task = res.data;

  const run = async (fn: () => Promise<unknown>, reloadTimer = false) => {
    setError(undefined);
    setBusy(true);
    try {
      await fn();
      await res.reload();
      if (reloadTimer) await timer.reload();
    } catch (ex) {
      setError(actionError(ex, t("work.error")));
      await res.reload();
    } finally {
      setBusy(false);
    }
  };

  if (res.error) return <Alert tone="danger">{toFormErrors(res.error).form}</Alert>;
  if (!task)
    return (
      <Card>
        <SkeletonRows rows={6} />
      </Card>
    );

  const setStatus = (status: TaskStatus) =>
    run(async () => {
      try {
        const saved = await api<TaskSaved>(`/api/v1/tasks/${task.id}`, {
          method: "PATCH",
          body: { version: task.version, status },
          offline: { label: t("offline.label.taskStatus", { title: task.title, status: t(`work.status.${status}`) }), base: task },
        });
        setNotice(saved.next_task_id ? { text: t("work.task.nextCreated"), next: saved.next_task_id } : undefined);
      } catch (ex) {
        if (!isQueued(ex)) throw ex;
        setNotice({ text: t("offline.queued") });
      }
    });
  const assign = (userId: string | null) =>
    run(() => api<Task>(`/api/v1/tasks/${task.id}/assign`, { method: "POST", body: { version: task.version, assignee_user_id: userId } }));
  const overdue = task.status !== "done" && isPast(task.due_date);
  const est = task.estimate_minutes ?? 0;
  const canTake = !task.assignee_user_id && task.can_edit;
  const canRelease = task.assignee_user_id === myId;

  return (
    <>
      <Link href={task.project_id ? `/work/project?id=${task.project_id}` : "/work/tasks"} className="mb-4 inline-flex items-center gap-1.5 text-[13px] text-ink-muted hover:text-ink">
        <ArrowLeft className="size-4" aria-hidden />
        {task.project_name ?? t("nav.tasks")}
      </Link>
      <header className="mb-6 flex flex-col gap-4 lg:flex-row lg:items-start lg:justify-between">
        <div className="min-w-0">
          <div className="mb-1.5 flex flex-wrap items-center gap-2">
            {task.key && <span className="font-mono text-[13px] text-ink-subtle">{task.key}</span>}
            <Badge tone={taskStatusTone[task.status]}>{t(`work.status.${task.status}`)}</Badge>
            <Badge tone={priorityTone[task.priority]}>{t(`work.priority.${task.priority}`)}</Badge>
            {task.blocked && task.status !== "done" && (
              <Badge tone="warning">
                <Lock className="size-3" aria-hidden />
                {t("work.task.blocked")}
              </Badge>
            )}
            {task.recurrence && (
              <Badge tone="neutral">
                <Repeat className="size-3" aria-hidden />
                {t(`work.repeat.${task.recurrence.freq}`)}
                {task.recurrence.interval > 1 && ` ×${task.recurrence.interval}`}
              </Badge>
            )}
          </div>
          <h1 className={cn("text-[24px] leading-tight font-semibold tracking-[-0.02em]", task.status === "done" && "text-ink-muted")}>{task.title}</h1>
        </div>
        <div className="flex shrink-0 flex-wrap items-center gap-2">
          <TimerButton taskId={task.id} running={timer.data ?? null} onChange={async () => { await timer.reload(); await res.reload(); }} onError={setError} />
          {task.can_edit && (
            <Select aria-label={t("work.field.status")} value={task.status} disabled={busy} onChange={(e) => void setStatus(e.target.value as TaskStatus)} className="h-8 w-36 text-[13px]">
              {TASK_STATUSES.map((s) => (
                <option key={s} value={s}>
                  {t(`work.status.${s}`)}
                </option>
              ))}
            </Select>
          )}
          {task.can_edit && (
            <Button size="sm" onClick={() => setEditing(true)}>
              <Pencil className="size-3.5" aria-hidden />
              {t("common.edit")}
            </Button>
          )}
          {(task.created_by === myId || can("work.tasks.delete")) && (
            <Button size="sm" variant="ghost" onClick={() => setDeleting(true)} aria-label={t("common.delete")}>
              <Trash2 className="size-4" aria-hidden />
            </Button>
          )}
        </div>
      </header>
      {error && (
        <div className="mb-4">
          <Alert tone="danger">{error}</Alert>
        </div>
      )}
      {notice && (
        <div className="mb-4">
          <Alert tone="success">
            {notice.text}{" "}
            {notice.next && (
              <Link href={`/work/task?id=${notice.next}`} className="font-medium underline">
                {t("work.task.openNext")}
              </Link>
            )}
          </Alert>
        </div>
      )}
      <div className="grid gap-5 lg:grid-cols-[minmax(0,1fr)_320px]">
        <div className="flex min-w-0 flex-col gap-5">
          <Card className="p-5">
            <h2 className="mb-2 text-[13px] font-semibold text-ink-muted">{t("work.field.description")}</h2>
            {task.description ? (
              <p className="text-[14px] leading-6 whitespace-pre-wrap">{task.description}</p>
            ) : (
              <p className="text-[13.5px] text-ink-subtle">{t("work.task.noDescription")}</p>
            )}
          </Card>
          <CustomFieldsCard entity="task" record={task} />
          <Checklist task={task} onChange={res.reload} onError={setError} />
          <Card className="p-5">
            <div className="mb-3 flex items-center justify-between">
              <h2 className="text-[15px] font-semibold">{t("work.deps.title")}</h2>
              {task.can_edit && (
                <Button size="sm" variant="ghost" onClick={() => setLinking(true)}>
                  <Link2 className="size-3.5" aria-hidden />
                  {t("work.deps.add")}
                </Button>
              )}
            </div>
            <DepList
              label={t("work.deps.waitsFor")}
              items={task.depends_on}
              empty={t("work.deps.none")}
              onRemove={task.can_edit ? (l) => run(() => api(`/api/v1/tasks/${task.id}/dependencies/${l.id}`, { method: "DELETE" })) : undefined}
            />
            {task.blocking.length > 0 && <DepList label={t("work.deps.blocking")} items={task.blocking} empty="" />}
          </Card>
          <Comments task={task} onChange={res.reload} onError={setError} />
        </div>
        <aside className="flex flex-col gap-5">
          <Card className="p-5">
            <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-3 text-[13.5px]">
              <dt className="text-ink-subtle">{t("work.field.assignee")}</dt>
              <dd className="flex flex-wrap items-center gap-2">
                {task.assignee_name ? (
                  <>
                    <MemberAvatar name={task.assignee_name} seed={task.assignee_user_id ?? task.assignee_name} size="sm" />
                    <span>{task.assignee_name}</span>
                  </>
                ) : (
                  <span className="text-ink-subtle">{t("work.task.unassigned")}</span>
                )}
                {canTake && (
                  <Button size="sm" variant="ghost" onClick={() => void assign(myId)} disabled={busy}>
                    <Hand className="size-3.5" aria-hidden />
                    {t("work.task.take")}
                  </Button>
                )}
                {canRelease && !can("work.tasks.assign") && (
                  <Button size="sm" variant="ghost" onClick={() => void assign(null)} disabled={busy}>
                    {t("work.task.release")}
                  </Button>
                )}
              </dd>
              <dt className="text-ink-subtle">{t("work.field.project")}</dt>
              <dd>
                {task.project_id ? (
                  <Link href={`/work/project?id=${task.project_id}`} className="inline-flex items-center gap-1.5 hover:underline">
                    <span className="size-2 rounded-full" style={{ backgroundColor: task.project_color ?? undefined }} aria-hidden />
                    {task.project_name}
                  </Link>
                ) : (
                  t("work.field.personal")
                )}
              </dd>
              {task.milestone_name && (
                <>
                  <dt className="text-ink-subtle">{t("work.field.milestone")}</dt>
                  <dd>{task.milestone_name}</dd>
                </>
              )}
              <dt className="text-ink-subtle">{t("work.field.start")}</dt>
              <dd>{task.start_date ? formatDate(new Date(`${task.start_date}T00:00:00`)) : "—"}</dd>
              <dt className="text-ink-subtle">{t("work.field.due")}</dt>
              <dd className={cn(overdue && "font-medium text-danger")}>{task.due_date ? formatDate(new Date(`${task.due_date}T00:00:00`)) : "—"}</dd>
              <dt className="text-ink-subtle">{t("work.field.logged")}</dt>
              <dd>
                <span className="font-mono tabular-nums">{formatMinutes(task.logged_minutes)}</span>
                {est > 0 && <span className="text-ink-subtle"> / {formatMinutes(est)}</span>}
                {est > 0 && (
                  <div className="mt-1.5 h-1.5 overflow-hidden rounded-full bg-surface-sunken" role="progressbar" aria-valuenow={progress(task.logged_minutes, est)} aria-valuemin={0} aria-valuemax={100}>
                    <div className={cn("h-full rounded-full", task.logged_minutes > est ? "bg-danger" : "bg-accent")} style={{ width: `${Math.min(100, progress(task.logged_minutes, est))}%` }} />
                  </div>
                )}
              </dd>
              <dt className="text-ink-subtle">{t("work.field.createdBy")}</dt>
              <dd className="text-ink-muted">
                {task.created_by_name ?? "—"} · {formatRelative(new Date(task.created_at))}
              </dd>
              {task.completed_at && (
                <>
                  <dt className="text-ink-subtle">{t("work.field.completed")}</dt>
                  <dd className="text-ink-muted">{formatDateTime(new Date(task.completed_at))}</dd>
                </>
              )}
            </dl>
          </Card>
          <Card className="overflow-hidden">
            <div className="flex items-center justify-between border-b border-border px-5 py-3">
              <h2 className="text-[15px] font-semibold">{t("work.time.title")}</h2>
              <Button size="sm" variant="ghost" onClick={() => setLogging(true)}>
                <Plus className="size-3.5" aria-hidden />
                {t("work.time.log")}
              </Button>
            </div>
            {task.time_entries.length === 0 ? (
              <p className="px-5 py-4 text-[13px] text-ink-subtle">{t("work.time.none")}</p>
            ) : (
              <ul className="divide-y divide-border">
                {task.time_entries.map((e) => (
                  <EntryRow key={e.id} entry={e} onDelete={e.can_edit && !e.running ? () => run(() => api(`/api/v1/time-entries/${e.id}`, { method: "DELETE" })) : undefined} />
                ))}
              </ul>
            )}
          </Card>
        </aside>
      </div>
      <TaskSheet
        open={editing}
        task={task}
        projects={projects}
        members={members}
        onClose={() => setEditing(false)}
        onSaved={(_, next) => {
          setNotice(next ? { text: t("work.task.nextCreated"), next } : undefined);
          void res.reload();
        }}
      />
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        title={t("work.task.deleteTitle")}
        description={t("work.task.deleteBody", { title: task.title })}
        confirmLabel={t("common.delete")}
        busy={busy}
        error={error}
        onConfirm={() =>
          void run(async () => {
            await api(`/api/v1/tasks/${task.id}`, { method: "DELETE" });
            router.push(task.project_id ? `/work/project?id=${task.project_id}` : "/work/tasks");
          })
        }
      />
      <LinkDialog open={linking} task={task} onClose={() => setLinking(false)} onLinked={() => void res.reload()} />
      <LogTimeDialog open={logging} taskId={task.id} onClose={() => setLogging(false)} onLogged={() => void res.reload()} />
    </>
  );
}

function EntryRow({ entry, onDelete }: { entry: TimeEntry; onDelete?: () => void }) {
  const { formatDate } = useI18n();
  const { t } = useI18n();
  return (
    <li className="flex items-start gap-3 px-5 py-3">
      <div className="min-w-0 flex-1">
        <p className="text-[13.5px]">
          <span className="font-medium">{entry.user_name}</span>
          <span className="text-ink-subtle"> · {formatDate(new Date(entry.started_at))}</span>
        </p>
        {entry.note && <p className="truncate text-[12.5px] text-ink-muted">{entry.note}</p>}
      </div>
      <span className={cn("font-mono text-[13px] tabular-nums", entry.running && "text-accent")}>{entry.running ? t("work.time.runningShort") : formatMinutes(entry.minutes)}</span>
      {onDelete && (
        <Button variant="ghost" size="icon" className="-my-1 size-7" onClick={onDelete} aria-label={t("common.delete")}>
          <X className="size-3.5" aria-hidden />
        </Button>
      )}
    </li>
  );
}

function DepList({ label, items, empty, onRemove }: { label: string; items: TaskLink[]; empty: string; onRemove?: (l: TaskLink) => void }) {
  const { t } = useI18n();
  return (
    <div className="mb-2">
      <p className="mb-1.5 text-[12px] font-medium tracking-wide text-ink-subtle uppercase">{label}</p>
      {items.length === 0 ? (
        <p className="text-[13px] text-ink-subtle">{empty}</p>
      ) : (
        <ul className="flex flex-col gap-1">
          {items.map((l) => (
            <li key={l.id} className="flex items-center gap-2 rounded-md border border-border px-3 py-2">
              <Badge tone={taskStatusTone[l.status]}>{t(`work.status.${l.status}`)}</Badge>
              <Link href={`/work/task?id=${l.id}`} className="min-w-0 flex-1 truncate text-[13.5px] hover:underline">
                {l.key && <span className="mr-1.5 font-mono text-[12px] text-ink-subtle">{l.key}</span>}
                {l.title}
              </Link>
              {onRemove && (
                <Button variant="ghost" size="icon" className="size-7" onClick={() => onRemove(l)} aria-label={t("work.deps.remove", { title: l.title })}>
                  <X className="size-3.5" aria-hidden />
                </Button>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function Checklist({ task, onChange, onError }: { task: TaskDetail; onChange: () => Promise<void>; onError: (m: string) => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [body, setBody] = useState("");
  const [busy, setBusy] = useState(false);
  // Ticks show at once; the server's answer replaces them on reload.
  const [ticks, setTicks] = useState<Record<string, boolean>>({});
  const items = task.checklist.map((i) => (i.id in ticks ? { ...i, done: ticks[i.id]! } : i));
  const done = items.filter((i) => i.done).length;
  const call = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await fn();
      await onChange();
    } catch (ex) {
      onError(actionError(ex, t("work.error")));
    } finally {
      setTicks({});
      setBusy(false);
    }
  };
  const add = (e: FormEvent) => {
    e.preventDefault();
    if (!body.trim()) return;
    void call(async () => {
      await api<ChecklistItem[]>(`/api/v1/tasks/${task.id}/checklist`, { method: "POST", body: { body } });
      setBody("");
    });
  };
  return (
    <Card className="p-5">
      <div className="mb-3 flex items-center justify-between gap-3">
        <h2 className="text-[15px] font-semibold">{t("work.checklist.title")}</h2>
        {items.length > 0 && (
          <span className="font-mono text-[12.5px] text-ink-muted tabular-nums">
            {done}/{items.length}
          </span>
        )}
      </div>
      {items.length > 0 && (
        <div className="mb-3 h-1 overflow-hidden rounded-full bg-surface-sunken" aria-hidden>
          <div className="h-full rounded-full bg-success transition-[width]" style={{ width: `${progress(done, items.length)}%` }} />
        </div>
      )}
      <ul className="flex flex-col">
        {items.map((i) => (
          <li key={i.id} className="group flex items-center gap-2.5 rounded px-1 py-1.5 hover:bg-surface-sunken/60">
            <input
              type="checkbox"
              checked={i.done}
              disabled={!task.can_edit || busy}
              onChange={() => {
                setTicks((x) => ({ ...x, [i.id]: !i.done }));
                void call(() => api(`/api/v1/checklist-items/${i.id}`, { method: "PATCH", body: { done: !i.done } }));
              }}
              className="size-4 accent-[var(--accent)]"
              aria-label={i.body}
            />
            <span className={cn("flex-1 text-[13.5px]", i.done && "text-ink-subtle line-through")}>{i.body}</span>
            {task.can_edit && (
              <Button
                variant="ghost"
                size="icon"
                className="size-7 opacity-100 lg:opacity-0 lg:group-hover:opacity-100 lg:focus-visible:opacity-100"
                onClick={() => void call(() => api(`/api/v1/checklist-items/${i.id}`, { method: "DELETE" }))}
                aria-label={t("work.checklist.remove", { item: i.body })}
              >
                <X className="size-3.5" aria-hidden />
              </Button>
            )}
          </li>
        ))}
      </ul>
      {task.can_edit && (
        <form onSubmit={add} className="mt-2 flex gap-2">
          <Input value={body} onChange={(e) => setBody(e.target.value)} placeholder={t("work.checklist.placeholder")} aria-label={t("work.checklist.add")} maxLength={300} />
          <Button type="submit" disabled={!body.trim() || busy}>
            <Check className="size-4" aria-hidden />
            {t("work.checklist.add")}
          </Button>
        </form>
      )}
    </Card>
  );
}

function Comments({ task, onChange, onError }: { task: TaskDetail; onChange: () => Promise<void>; onError: (m: string) => void }) {
  const { t, formatRelative } = useI18n();
  const { api } = useCompany();
  const [body, setBody] = useState("");
  const [busy, setBusy] = useState(false);
  const call = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await fn();
      await onChange();
    } catch (ex) {
      onError(actionError(ex, t("work.error")));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Card className="p-5">
      <h2 className="mb-3 text-[15px] font-semibold">
        {t("work.comments.title")} <span className="font-mono text-[12.5px] font-normal text-ink-subtle">{task.comments.length}</span>
      </h2>
      {task.comments.length === 0 && <p className="mb-3 text-[13px] text-ink-subtle">{t("work.comments.none")}</p>}
      <ol className="mb-4 flex flex-col gap-4">
        {task.comments.map((c) => (
          <li key={c.id} className="group flex gap-3">
            <MemberAvatar name={c.author_name} seed={c.author_user_id} size="sm" />
            <div className="min-w-0 flex-1">
              <p className="text-[12.5px]">
                <span className="font-medium">{c.author_name}</span> <span className="text-ink-subtle">· {formatRelative(new Date(c.created_at))}</span>
              </p>
              <p className="mt-0.5 text-[13.5px] leading-6 whitespace-pre-wrap">{c.body}</p>
            </div>
            {c.can_delete && (
              <Button
                variant="ghost"
                size="icon"
                className="size-7 opacity-100 lg:opacity-0 lg:group-hover:opacity-100 lg:focus-visible:opacity-100"
                onClick={() => void call(() => api(`/api/v1/task-comments/${c.id}`, { method: "DELETE" }))}
                aria-label={t("work.comments.delete")}
              >
                <Trash2 className="size-3.5" aria-hidden />
              </Button>
            )}
          </li>
        ))}
      </ol>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (!body.trim()) return;
          void call(async () => {
            try {
              await api(`/api/v1/tasks/${task.id}/comments`, {
                method: "POST",
                body: { body },
                offline: { label: t("offline.label.comment", { title: task.title }) },
              });
            } catch (ex) {
              if (!isQueued(ex)) throw ex;
            }
            setBody("");
          });
        }}
        className="flex flex-col gap-2"
      >
        <textarea
          rows={3}
          value={body}
          onChange={(e) => setBody(e.target.value)}
          placeholder={t("work.comments.placeholder")}
          aria-label={t("work.comments.add")}
          className="w-full resize-y rounded-md border border-border bg-surface-raised px-3 py-2 text-[13.5px] leading-6 outline-none focus:border-accent focus:ring-2 focus:ring-accent/20"
        />
        <div className="flex justify-end">
          <Button type="submit" variant="primary" size="sm" loading={busy} disabled={!body.trim()}>
            {t("work.comments.add")}
          </Button>
        </div>
      </form>
    </Card>
  );
}

/** Pick a task in the same project (or another personal task) to wait for. */
function LinkDialog({ open, task, onClose, onLinked }: { open: boolean; task: TaskDetail; onClose: () => void; onLinked: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [q, setQ] = useState("");
  const [error, setError] = useState<string>();
  const fetcher = useCallback(
    () => api<TaskPage>(`/api/v1/tasks${query({ project_id: task.project_id ?? undefined, assignee: task.project_id ? undefined : "me", status: "all", q: q.trim() || undefined, per_page: 30, sort: "recent" })}`),
    [api, task.project_id, q],
  );
  const list = useResource(open ? fetcher : null);
  const taken = new Set([task.id, ...task.depends_on.map((d) => d.id)]);
  const options = (list.data?.data ?? []).filter((x) => !taken.has(x.id) && (task.project_id ? true : !x.project_id));
  return (
    <Dialog open={open} onClose={onClose} title={t("work.deps.addTitle")} description={t("work.deps.addHint")}>
      <div className="flex flex-col gap-3">
        {error && <Alert tone="danger">{error}</Alert>}
        <Input type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("work.tasks.search")} aria-label={t("work.tasks.search")} autoFocus />
        <ul className="flex max-h-72 flex-col gap-1 overflow-y-auto">
          {options.map((x) => (
            <li key={x.id}>
              <button
                type="button"
                className="flex w-full items-center gap-2 rounded-md border border-border px-3 py-2 text-left text-[13.5px] hover:border-border-strong"
                onClick={async () => {
                  setError(undefined);
                  try {
                    await api(`/api/v1/tasks/${task.id}/dependencies`, { method: "POST", body: { depends_on_id: x.id } });
                    onLinked();
                    onClose();
                  } catch (ex) {
                    setError(actionError(ex, t("work.error")));
                  }
                }}
              >
                <Badge tone={taskStatusTone[x.status]}>{t(`work.status.${x.status}`)}</Badge>
                {x.key && <span className="font-mono text-[12px] text-ink-subtle">{x.key}</span>}
                <span className="truncate">{x.title}</span>
              </button>
            </li>
          ))}
          {list.data && options.length === 0 && <li className="py-4 text-center text-[13px] text-ink-subtle">{t("work.deps.noCandidates")}</li>}
        </ul>
      </div>
    </Dialog>
  );
}

function TaskRouter() {
  const id = useSearchParams().get("id");
  const { t } = useI18n();
  if (!id) return <EmptyState icon={Lock} title={t("work.task.missing")} />;
  return <TaskView id={id} />;
}

export default function TaskPage() {
  return (
    <Suspense>
      <TaskRouter />
    </Suspense>
  );
}
