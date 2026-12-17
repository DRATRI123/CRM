"use client";

import { Suspense, useCallback, useEffect, useState } from "react";
import { useRouter, useSearchParams } from "next/navigation";
import { KanbanSquare, List, ListChecks, Plus, Search } from "lucide-react";

import { CustomListControls, CustomRowValues, useCustomListState } from "@/components/custom/entity-fields";
import { useMembers } from "@/components/crm/hooks";
import { Pager } from "@/components/crm/pager";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { Tabs } from "@/components/ui/tabs";
import { useProjectOptions } from "@/components/work/hooks";
import { TaskBoard } from "@/components/work/task-board";
import { TaskRow } from "@/components/work/task-card";
import { TaskSheet, type TaskPreset } from "@/components/work/task-sheet";
import type { TaskPage, TaskStatus } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { TASK_PRIORITIES, TASK_STATUSES } from "@/lib/work";
import { useResource } from "@/lib/use-resource";

type Who = "me" | "all";
type View = "list" | "board";

function TasksView() {
  const { t } = useI18n();
  const router = useRouter();
  const params = useSearchParams();
  const { api, active, can } = useCompany();
  const allowed = can("work.tasks.view");
  const projects = useProjectOptions();
  const { members } = useMembers();
  const [who, setWho] = useState<Who>(params.get("who") === "all" ? "all" : "me");
  const [view, setView] = useState<View>(params.get("view") === "board" ? "board" : "list");
  const [status, setStatus] = useState(params.get("status") ?? "open");
  const [priority, setPriority] = useState("");
  const [projectId, setProjectId] = useState(params.get("project") ?? "");
  const [due, setDue] = useState(params.get("due") ?? "");
  const [sort, setSort] = useState("due");
  const [page, setPage] = useState(1);
  const [q, setQ] = useState("");
  const [debounced, setDebounced] = useState("");
  const [creating, setCreating] = useState<TaskPreset | null>(null);
  const [boardKey, setBoardKey] = useState(0);
  const [notice, setNotice] = useState<string>();
  useEffect(() => {
    const h = setTimeout(() => {
      setDebounced(q.trim());
      setPage(1);
    }, 250);
    return () => clearTimeout(h);
  }, [q]);

  const assignee = who === "me" ? "me" : undefined;
  const cl = useCustomListState("task");
  const fetcher = useCallback(
    () => api<TaskPage>(`/api/v1/tasks${query({ assignee, status, priority, project_id: projectId, due, sort, q: debounced, custom: cl.param, page, per_page: 50 })}`),
    [api, assignee, status, priority, projectId, due, sort, debounced, cl.param, page],
  );
  const list = useResource(active && allowed && view === "list" ? fetcher : null);
  const filtered = !!(debounced || priority || projectId || due || cl.param || status !== "open");
  const reset = <T,>(fn: (v: T) => void) => (v: T) => {
    fn(v);
    setPage(1);
  };

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.work")}
        title={t("nav.tasks")}
        description={t("work.tasks.subtitle")}
        actions={
          allowed &&
          can("work.tasks.create") && (
            <Button variant="primary" onClick={() => setCreating({ project_id: projectId || undefined })}>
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
          <div className="mb-4 flex flex-col gap-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <Tabs<Who>
                value={who}
                onChange={reset(setWho)}
                label={t("work.tasks.whose")}
                items={[
                  { key: "me", label: t("work.tasks.mine") },
                  { key: "all", label: t("work.tasks.everyone") },
                ]}
              />
              <Tabs<View>
                value={view}
                onChange={setView}
                label={t("work.tasks.view")}
                items={[
                  { key: "list", label: t("work.tasks.list") },
                  { key: "board", label: t("work.tasks.board") },
                ]}
              />
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <div className="relative w-full sm:w-64">
                <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
                <Input type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("work.tasks.search")} aria-label={t("work.tasks.search")} className="pl-9" />
              </div>
              <Select aria-label={t("work.field.project")} value={projectId} onChange={(e) => reset(setProjectId)(e.target.value)} className="h-9 w-full text-[13px] sm:w-48">
                <option value="">{t("work.tasks.allProjects")}</option>
                {projects.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.code} · {p.name}
                  </option>
                ))}
              </Select>
              {view === "list" && (
                <>
                  <Select aria-label={t("work.field.status")} value={status} onChange={(e) => reset(setStatus)(e.target.value)} className="h-9 w-[calc(50%-0.25rem)] text-[13px] sm:w-40">
                    <option value="open">{t("work.tasks.openOnly")}</option>
                    <option value="all">{t("work.tasks.anyStatus")}</option>
                    {TASK_STATUSES.map((s) => (
                      <option key={s} value={s}>
                        {t(`work.status.${s}`)}
                      </option>
                    ))}
                  </Select>
                  <Select aria-label={t("work.field.priority")} value={priority} onChange={(e) => reset(setPriority)(e.target.value)} className="h-9 w-[calc(50%-0.25rem)] text-[13px] sm:w-36">
                    <option value="">{t("work.tasks.anyPriority")}</option>
                    {TASK_PRIORITIES.map((p) => (
                      <option key={p} value={p}>
                        {t(`work.priority.${p}`)}
                      </option>
                    ))}
                  </Select>
                  <Select aria-label={t("work.field.due")} value={due} onChange={(e) => reset(setDue)(e.target.value)} className="h-9 w-[calc(50%-0.25rem)] text-[13px] sm:w-36">
                    <option value="">{t("work.tasks.anyDue")}</option>
                    <option value="overdue">{t("work.due.overdue")}</option>
                    <option value="today">{t("work.due.today")}</option>
                    <option value="week">{t("work.due.week")}</option>
                  </Select>
                  <Select aria-label={t("work.tasks.sort")} value={sort} onChange={(e) => reset(setSort)(e.target.value)} className="h-9 w-[calc(50%-0.25rem)] text-[13px] sm:w-36">
                    <option value="due">{t("work.sort.due")}</option>
                    <option value="priority">{t("work.sort.priority")}</option>
                    <option value="recent">{t("work.sort.recent")}</option>
                    <option value="title">{t("work.sort.title")}</option>
                  </Select>
                  <CustomListControls state={cl} members={members} onChange={() => setPage(1)} />
                </>
              )}
            </div>
          </div>
          {notice && (
            <div className="mb-3">
              <Alert tone="success">{notice}</Alert>
            </div>
          )}
          {view === "board" ? (
            <TaskBoard
              key={`${boardKey}:${who}:${projectId}`}
              projectId={projectId || undefined}
              assignee={assignee}
              q={debounced || undefined}
              showProject={!projectId}
              onAdd={(s: TaskStatus) => setCreating({ status: s, project_id: projectId || undefined })}
              onChanged={setNotice}
            />
          ) : (
            <Card className="overflow-hidden">
              {list.error ? (
                <div className="p-4">
                  <Alert tone="danger">{toFormErrors(list.error).form}</Alert>
                </div>
              ) : !list.data ? (
                <SkeletonRows rows={6} />
              ) : list.data.data.length === 0 ? (
                <EmptyState
                  icon={filtered ? Search : ListChecks}
                  title={filtered ? t("work.tasks.noMatch") : t("work.tasks.empty")}
                  description={filtered ? t("work.tasks.noMatchHint") : t("work.tasks.emptyHint")}
                  action={
                    !filtered &&
                    can("work.tasks.create") && (
                      <Button variant="primary" onClick={() => setCreating({})}>
                        <Plus className="size-4" aria-hidden />
                        {t("work.task.new")}
                      </Button>
                    )
                  }
                />
              ) : (
                <>
                  <ul className="divide-y divide-border">
                    {list.data.data.map((task) => (
                      <TaskRow key={task.id} task={task} showProject={!projectId} extra={<CustomRowValues columns={cl.columns} data={task.custom_data} members={members} className="mt-1.5" />} />
                    ))}
                  </ul>
                  <Pager page={list.data.page} perPage={list.data.per_page} total={list.data.total} onPage={setPage} />
                </>
              )}
            </Card>
          )}
          <p className="mt-3 flex items-center gap-1.5 text-[12px] text-ink-subtle">
            {view === "board" ? <KanbanSquare className="size-3.5" aria-hidden /> : <List className="size-3.5" aria-hidden />}
            {view === "board" ? t("work.tasks.boardHint") : t("work.tasks.listHint")}
          </p>
        </>
      )}
      <TaskSheet
        open={!!creating}
        task={null}
        preset={creating ?? undefined}
        projects={projects}
        members={members}
        onClose={() => setCreating(null)}
        onSaved={(task) => {
          if (view === "board") {
            setBoardKey((k) => k + 1);
            setNotice(undefined);
          } else router.push(`/work/task?id=${task.id}`);
        }}
      />
    </>
  );
}

export default function TasksPage() {
  return (
    <Suspense>
      <TasksView />
    </Suspense>
  );
}
