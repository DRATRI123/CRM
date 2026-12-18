"use client";

import { RecordDocuments } from "@/components/documents/document-row";
import { Suspense, useCallback, useState, type FormEvent } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowLeft, Check, Diamond, FolderKanban, GanttChart, List, Pencil, Plus, Trash2, UserPlus, Users, X } from "lucide-react";

import { useMembers } from "@/components/crm/hooks";
import { MemberAvatar } from "@/components/org/member-avatar";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog } from "@/components/ui/dialog";
import { Alert } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { Tabs } from "@/components/ui/tabs";
import { Gantt } from "@/components/work/gantt";
import { useProjectOptions } from "@/components/work/hooks";
import { ProjectSheet } from "@/components/work/project-sheet";
import { TaskBoard } from "@/components/work/task-board";
import { TaskRow } from "@/components/work/task-card";
import { TaskSheet, type TaskPreset } from "@/components/work/task-sheet";
import type { Milestone, ProjectDetail, ProjectMember, TaskPage, TaskStatus, Timeline } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { actionError, toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { isoDate } from "@/lib/sales";
import { formatMinutes, progress, projectStatusTone } from "@/lib/work";
import { useResource } from "@/lib/use-resource";

type Tab = "board" | "list" | "timeline" | "milestones" | "members" | "documents";

function ProjectView({ id }: { id: string }) {
  const { t, formatDate } = useI18n();
  const router = useRouter();
  const params = useSearchParams();
  const { api, active } = useCompany();
  const fetcher = useCallback(() => api<ProjectDetail>(`/api/v1/projects/${id}`), [api, id]);
  const res = useResource(active ? fetcher : null);
  const projects = useProjectOptions();
  const { members } = useMembers();
  const initialTab = params.get("tab") as Tab | null;
  const [tab, setTab] = useState<Tab>(initialTab && ["board", "list", "timeline", "milestones", "members", "documents"].includes(initialTab) ? initialTab : "board");
  const [editing, setEditing] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [creating, setCreating] = useState<TaskPreset | null>(null);
  const [boardKey, setBoardKey] = useState(0);
  const [notice, setNotice] = useState<string>();
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState(false);
  const p = res.data;

  if (res.error) return <Alert tone="danger">{toFormErrors(res.error).form}</Alert>;
  if (!p)
    return (
      <Card>
        <SkeletonRows rows={6} />
      </Card>
    );

  const pct = progress(p.done_count, p.task_count);
  const refresh = async () => {
    setBoardKey((k) => k + 1);
    await res.reload();
  };

  return (
    <>
      <Link href="/work/projects" className="mb-4 inline-flex items-center gap-1.5 text-[13px] text-ink-muted hover:text-ink">
        <ArrowLeft className="size-4" aria-hidden />
        {t("nav.projects")}
      </Link>
      <header className="mb-5 flex flex-col gap-4 lg:flex-row lg:items-start lg:justify-between">
        <div className="flex min-w-0 items-start gap-3">
          <span className="mt-1 grid size-10 shrink-0 place-items-center rounded-lg font-mono text-[12px] font-semibold text-white" style={{ backgroundColor: p.color }} aria-hidden>
            {p.code.slice(0, 3)}
          </span>
          <div className="min-w-0">
            <div className="mb-1 flex flex-wrap items-center gap-2">
              <span className="font-mono text-[13px] text-ink-subtle">{p.code}</span>
              <Badge tone={projectStatusTone[p.status]}>{t(`work.pstatus.${p.status}`)}</Badge>
              {!p.is_member && <Badge tone="neutral">{t("work.project.notMember")}</Badge>}
            </div>
            <h1 className="text-[24px] leading-tight font-semibold tracking-[-0.02em]">{p.name}</h1>
            <p className="mt-1 text-[13px] text-ink-muted">
              {[
                p.customer_name,
                p.owner_name && t("work.project.ownedBy", { name: p.owner_name }),
                p.start_date && p.due_date
                  ? `${formatDate(new Date(`${p.start_date}T00:00:00`))} → ${formatDate(new Date(`${p.due_date}T00:00:00`))}`
                  : p.due_date && t("work.projects.dueOn", { date: formatDate(new Date(`${p.due_date}T00:00:00`)) }),
              ]
                .filter(Boolean)
                .join(" · ")}
            </p>
          </div>
        </div>
        <div className="flex shrink-0 flex-wrap items-center gap-2">
          {p.can_create_tasks && (
            <Button variant="primary" onClick={() => setCreating({ project_id: p.id })}>
              <Plus className="size-4" aria-hidden />
              {t("work.task.new")}
            </Button>
          )}
          {p.can_edit && (
            <Button onClick={() => setEditing(true)}>
              <Pencil className="size-4" aria-hidden />
              {t("common.edit")}
            </Button>
          )}
          {p.can_delete && (
            <Button variant="ghost" onClick={() => setDeleting(true)} aria-label={t("common.delete")}>
              <Trash2 className="size-4" aria-hidden />
            </Button>
          )}
        </div>
      </header>
      {p.description && <p className="mb-5 max-w-3xl text-[14px] leading-6 whitespace-pre-wrap text-ink-muted">{p.description}</p>}
      <div className="mb-5 grid grid-cols-2 gap-3 lg:grid-cols-4">
        <Stat label={t("work.project.progress")} value={`${pct}%`} sub={t("work.projects.progress", { done: p.done_count, total: p.task_count })} bar={pct} color={p.color} />
        <Stat label={t("work.summary.overdue")} value={String(p.overdue_count)} danger={p.overdue_count > 0} />
        <Stat label={t("work.field.logged")} value={formatMinutes(p.logged_minutes)} />
        <Stat label={t("work.field.members")} value={String(p.member_count)} />
      </div>
      {notice && (
        <div className="mb-3">
          <Alert tone="success">{notice}</Alert>
        </div>
      )}
      {error && (
        <div className="mb-3">
          <Alert tone="danger">{error}</Alert>
        </div>
      )}
      <div className="mb-4 overflow-x-auto">
        <Tabs<Tab>
          value={tab}
          onChange={setTab}
          label={t("work.project.sections")}
          items={[
            { key: "board", label: t("work.tasks.board") },
            { key: "list", label: t("work.tasks.list") },
            { key: "timeline", label: t("work.project.timeline") },
            { key: "milestones", label: t("work.project.milestones") },
            { key: "members", label: t("work.field.members") },
            { key: "documents", label: t("doc.heading") },
          ]}
        />
      </div>
      {tab === "board" && (
        <TaskBoard
          key={boardKey}
          projectId={p.id}
          showProject={false}
          onAdd={p.can_create_tasks ? (s: TaskStatus) => setCreating({ project_id: p.id, status: s }) : undefined}
          onChanged={(n) => {
            setNotice(n);
            void res.reload();
          }}
        />
      )}
      {tab === "list" && <ProjectTasks key={boardKey} projectId={p.id} />}
      {tab === "timeline" && <ProjectTimeline key={boardKey} projectId={p.id} />}
      {tab === "milestones" && <Milestones project={p} onChange={res.reload} onError={setError} onAddTask={(m) => setCreating({ project_id: p.id, milestone_id: m.id, due_date: m.due_date })} />}
      {tab === "members" && <Members project={p} onChange={res.reload} onError={setError} />}
      {tab === "documents" && <RecordDocuments recordType="project" recordId={p.id} />}
      <TaskSheet
        open={!!creating}
        task={null}
        preset={creating ?? undefined}
        projects={projects}
        members={members}
        onClose={() => setCreating(null)}
        onSaved={() => {
          setNotice(undefined);
          void refresh();
        }}
      />
      <ProjectSheet open={editing} project={p} members={members} onClose={() => setEditing(false)} onSaved={() => void res.reload()} />
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        title={t("work.project.deleteTitle")}
        description={t("work.project.deleteBody", { name: p.name, n: p.task_count })}
        confirmLabel={t("common.delete")}
        busy={busy}
        error={error}
        onConfirm={async () => {
          setBusy(true);
          setError(undefined);
          try {
            await api(`/api/v1/projects/${p.id}`, { method: "DELETE" });
            router.push("/work/projects");
          } catch (ex) {
            setError(actionError(ex, t("work.error")));
          } finally {
            setBusy(false);
          }
        }}
      />
    </>
  );
}

function Stat({ label, value, sub, bar, color, danger }: { label: string; value: string; sub?: string; bar?: number; color?: string; danger?: boolean }) {
  return (
    <div className="rounded-lg border border-border bg-surface p-3.5 shadow-card">
      <p className="text-[11.5px] font-medium tracking-wide text-ink-subtle uppercase">{label}</p>
      <p className={cn("mt-1.5 font-mono text-[20px] leading-none font-medium tabular-nums", danger && "text-danger")}>{value}</p>
      {sub && <p className="mt-1.5 truncate text-[12px] text-ink-muted">{sub}</p>}
      {bar !== undefined && (
        <div className="mt-2 h-1 overflow-hidden rounded-full bg-surface-sunken" aria-hidden>
          <div className="h-full rounded-full" style={{ width: `${bar}%`, backgroundColor: color }} />
        </div>
      )}
    </div>
  );
}

function ProjectTasks({ projectId }: { projectId: string }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [status, setStatus] = useState("open");
  const fetcher = useCallback(() => api<TaskPage>(`/api/v1/tasks${query({ project_id: projectId, status, per_page: 200 })}`), [api, projectId, status]);
  const res = useResource(fetcher);
  return (
    <Card className="overflow-hidden">
      <div className="flex items-center justify-between border-b border-border px-5 py-3">
        <p className="text-[13px] text-ink-muted">{res.data ? t("work.project.taskCount", { n: res.data.total }) : ""}</p>
        <Select aria-label={t("work.field.status")} value={status} onChange={(e) => setStatus(e.target.value)} className="h-8 w-40 text-[13px]">
          <option value="open">{t("work.tasks.openOnly")}</option>
          <option value="all">{t("work.tasks.anyStatus")}</option>
          <option value="done">{t("work.status.done")}</option>
        </Select>
      </div>
      {res.error ? (
        <div className="p-4">
          <Alert tone="danger">{toFormErrors(res.error).form}</Alert>
        </div>
      ) : !res.data ? (
        <SkeletonRows rows={5} />
      ) : res.data.data.length === 0 ? (
        <EmptyState icon={List} title={t("work.tasks.empty")} />
      ) : (
        <ul className="divide-y divide-border">
          {res.data.data.map((task) => (
            <TaskRow key={task.id} task={task} showProject={false} />
          ))}
        </ul>
      )}
    </Card>
  );
}

function ProjectTimeline({ projectId }: { projectId: string }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const fetcher = useCallback(() => api<Timeline>(`/api/v1/projects/${projectId}/timeline`), [api, projectId]);
  const res = useResource(fetcher);
  if (res.error) return <Alert tone="danger">{toFormErrors(res.error).form}</Alert>;
  if (!res.data) return <div className="h-72 animate-pulse rounded-lg bg-surface-sunken" />;
  if (res.data.tasks.length === 0 && res.data.milestones.length === 0)
    return (
      <Card>
        <EmptyState icon={GanttChart} title={t("work.timeline.empty")} description={t("work.timeline.emptyHint")} />
      </Card>
    );
  return <Gantt data={res.data} />;
}

function Milestones({ project, onChange, onError, onAddTask }: { project: ProjectDetail; onChange: () => Promise<void>; onError: (m?: string) => void; onAddTask: (m: Milestone) => void }) {
  const { t, formatDate } = useI18n();
  const { api } = useCompany();
  const [name, setName] = useState("");
  const [due, setDue] = useState("");
  const [busy, setBusy] = useState(false);
  const call = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    onError(undefined);
    try {
      await fn();
      await onChange();
    } catch (ex) {
      onError(actionError(ex, t("work.error")));
    } finally {
      setBusy(false);
    }
  };
  const add = (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim() || !due) return;
    void call(async () => {
      await api<Milestone[]>(`/api/v1/projects/${project.id}/milestones`, { method: "POST", body: { name, due_date: due } });
      setName("");
      setDue("");
    });
  };
  const today = isoDate(new Date());
  return (
    <Card className="overflow-hidden">
      {project.milestones.length === 0 ? (
        <EmptyState icon={Diamond} title={t("work.milestones.empty")} description={t("work.milestones.emptyHint")} />
      ) : (
        <ol className="divide-y divide-border">
          {project.milestones.map((m) => {
            const pct = progress(m.done_count, m.task_count);
            const late = !m.completed_at && m.due_date < today;
            return (
              <li key={m.id} className="flex flex-wrap items-center gap-3 px-5 py-3.5">
                <Diamond className={cn("size-4 shrink-0", m.completed_at ? "fill-success text-success" : "fill-accent text-accent")} aria-hidden />
                <div className="min-w-0 flex-1">
                  <p className={cn("text-[14px] font-medium", m.completed_at && "text-ink-muted line-through")}>{m.name}</p>
                  <p className={cn("text-[12.5px]", late ? "text-danger" : "text-ink-subtle")}>
                    {formatDate(new Date(`${m.due_date}T00:00:00`))} · {t("work.projects.progress", { done: m.done_count, total: m.task_count })}
                  </p>
                </div>
                <div className="hidden w-28 sm:block" aria-hidden>
                  <div className="h-1.5 overflow-hidden rounded-full bg-surface-sunken">
                    <div className="h-full rounded-full bg-accent" style={{ width: `${pct}%` }} />
                  </div>
                </div>
                {project.can_create_tasks && !m.completed_at && (
                  <Button size="sm" variant="ghost" onClick={() => onAddTask(m)}>
                    <Plus className="size-3.5" aria-hidden />
                    {t("work.milestones.addTask")}
                  </Button>
                )}
                {project.can_edit && (
                  <>
                    <Button
                      size="sm"
                      variant={m.completed_at ? "ghost" : "secondary"}
                      disabled={busy}
                      onClick={() => void call(() => api(`/api/v1/milestones/${m.id}`, { method: "PATCH", body: { version: m.version, completed: !m.completed_at } }))}
                    >
                      <Check className="size-3.5" aria-hidden />
                      {m.completed_at ? t("work.milestones.reopen") : t("work.milestones.complete")}
                    </Button>
                    <Button
                      variant="ghost"
                      size="icon"
                      className="size-8"
                      disabled={busy}
                      onClick={() => void call(() => api(`/api/v1/milestones/${m.id}`, { method: "DELETE" }))}
                      aria-label={t("work.milestones.delete", { name: m.name })}
                    >
                      <Trash2 className="size-4" aria-hidden />
                    </Button>
                  </>
                )}
              </li>
            );
          })}
        </ol>
      )}
      {project.can_edit && (
        <form onSubmit={add} className="flex flex-col gap-2 border-t border-border bg-surface-sunken/40 px-5 py-3.5 sm:flex-row">
          <Input value={name} onChange={(e) => setName(e.target.value)} placeholder={t("work.milestones.name")} aria-label={t("work.milestones.name")} maxLength={120} className="sm:flex-1" />
          <Input type="date" value={due} onChange={(e) => setDue(e.target.value)} aria-label={t("work.field.due")} className="sm:w-44" />
          <Button type="submit" disabled={!name.trim() || !due || busy}>
            <Plus className="size-4" aria-hidden />
            {t("work.milestones.add")}
          </Button>
        </form>
      )}
    </Card>
  );
}

function Members({ project, onChange, onError }: { project: ProjectDetail; onChange: () => Promise<void>; onError: (m?: string) => void }) {
  const { t, formatRelative } = useI18n();
  const { api } = useCompany();
  const { members } = useMembers();
  const [pick, setPick] = useState("");
  const [busy, setBusy] = useState(false);
  const inProject = new Set(project.members.map((m) => m.user_id));
  const candidates = members.filter((m) => !inProject.has(m.user_id));
  const call = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    onError(undefined);
    try {
      await fn();
      await onChange();
    } catch (ex) {
      onError(actionError(ex, t("work.error")));
    } finally {
      setBusy(false);
    }
  };
  const remove = (m: ProjectMember) => call(() => api(`/api/v1/projects/${project.id}/members/${m.user_id}`, { method: "DELETE" }));
  return (
    <Card className="overflow-hidden">
      <ul className="divide-y divide-border">
        {project.members.map((m) => (
          <li key={m.user_id} className="flex items-center gap-3 px-5 py-3">
            <MemberAvatar name={m.name} seed={m.user_id} />
            <div className="min-w-0 flex-1">
              <p className="truncate text-[14px] font-medium">
                {m.name}
                {m.user_id === project.owner_user_id && (
                  <Badge tone="info" className="ml-2">
                    {t("work.field.owner")}
                  </Badge>
                )}
              </p>
              <p className="truncate text-[12.5px] text-ink-subtle">
                {[m.job_title, t("work.members.openTasks", { n: m.open_tasks }), t("work.members.added", { when: formatRelative(new Date(m.added_at)) })].filter(Boolean).join(" · ")}
              </p>
            </div>
            {project.can_edit && m.user_id !== project.owner_user_id && (
              <Button variant="ghost" size="icon" className="size-8" disabled={busy} onClick={() => void remove(m)} aria-label={t("work.members.remove", { name: m.name })}>
                <X className="size-4" aria-hidden />
              </Button>
            )}
          </li>
        ))}
      </ul>
      {project.members.length === 0 && <EmptyState icon={Users} title={t("work.members.empty")} />}
      {project.can_edit && candidates.length > 0 && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (!pick) return;
            void call(async () => {
              await api(`/api/v1/projects/${project.id}/members`, { method: "POST", body: { user_id: pick } });
              setPick("");
            });
          }}
          className="flex flex-col gap-2 border-t border-border bg-surface-sunken/40 px-5 py-3.5 sm:flex-row"
        >
          <Select value={pick} onChange={(e) => setPick(e.target.value)} aria-label={t("work.members.add")} className="sm:flex-1">
            <option value="">{t("work.members.choose")}</option>
            {candidates.map((m) => (
              <option key={m.user_id} value={m.user_id}>
                {m.display_name || m.full_name}
                {m.job_title ? ` — ${m.job_title}` : ""}
              </option>
            ))}
          </Select>
          <Button type="submit" disabled={!pick || busy}>
            <UserPlus className="size-4" aria-hidden />
            {t("work.members.add")}
          </Button>
        </form>
      )}
    </Card>
  );
}

function ProjectRouter() {
  const id = useSearchParams().get("id");
  const { t } = useI18n();
  if (!id) return <EmptyState icon={FolderKanban} title={t("work.project.missing")} />;
  return <ProjectView id={id} />;
}

export default function ProjectPage() {
  return (
    <Suspense>
      <ProjectRouter />
    </Suspense>
  );
}
