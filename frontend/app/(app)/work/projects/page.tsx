"use client";

import { useCallback, useEffect, useState } from "react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { AlarmClock, FolderKanban, Plus, Search, Users } from "lucide-react";

import { useMembers } from "@/components/crm/hooks";
import { Pager } from "@/components/crm/pager";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { Tabs } from "@/components/ui/tabs";
import { ProjectSheet } from "@/components/work/project-sheet";
import type { ProjectPage } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { isPast } from "@/lib/sales";
import { formatMinutes, progress, PROJECT_STATUSES, projectStatusTone } from "@/lib/work";
import { useResource } from "@/lib/use-resource";

type Who = "all" | "mine";

export default function ProjectsPage() {
  const { t, formatDate } = useI18n();
  const router = useRouter();
  const { api, active, can } = useCompany();
  const allowed = can("work.projects.view");
  const { members } = useMembers();
  const [who, setWho] = useState<Who>("all");
  const [status, setStatus] = useState("");
  const [page, setPage] = useState(1);
  const [q, setQ] = useState("");
  const [debounced, setDebounced] = useState("");
  const [creating, setCreating] = useState(false);
  useEffect(() => {
    const h = setTimeout(() => {
      setDebounced(q.trim());
      setPage(1);
    }, 250);
    return () => clearTimeout(h);
  }, [q]);
  const fetcher = useCallback(
    () => api<ProjectPage>(`/api/v1/projects${query({ q: debounced, status, mine: who === "mine" ? "true" : undefined, page, per_page: 24 })}`),
    [api, debounced, status, who, page],
  );
  const res = useResource(active && allowed ? fetcher : null);
  const d = res.data;
  const filtered = !!(debounced || status || who === "mine");

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.work")}
        title={t("nav.projects")}
        description={t("work.projects.subtitle")}
        actions={
          d?.can_create && (
            <Button variant="primary" onClick={() => setCreating(true)}>
              <Plus className="size-4" aria-hidden />
              {t("work.project.new")}
            </Button>
          )
        }
      />
      {!allowed ? (
        <Alert tone="info">{t("work.noAccess")}</Alert>
      ) : (
        <>
          <div className="mb-4 flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
            <div className="flex flex-wrap items-center gap-2">
              <Tabs<Who>
                value={who}
                onChange={(v) => {
                  setWho(v);
                  setPage(1);
                }}
                label={t("work.projects.whose")}
                items={[
                  { key: "all", label: t("work.projects.all") },
                  { key: "mine", label: t("work.projects.mine") },
                ]}
              />
              <Select
                aria-label={t("work.field.status")}
                value={status}
                onChange={(e) => {
                  setStatus(e.target.value);
                  setPage(1);
                }}
                className="h-8 w-40 text-[13px]"
              >
                <option value="">{t("work.projects.anyStatus")}</option>
                {PROJECT_STATUSES.map((s) => (
                  <option key={s} value={s}>
                    {t(`work.pstatus.${s}`)}
                  </option>
                ))}
              </Select>
            </div>
            <div className="relative sm:w-72">
              <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
              <Input type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("work.projects.search")} aria-label={t("work.projects.search")} className="pl-9" />
            </div>
          </div>
          {res.error ? (
            <Alert tone="danger">{toFormErrors(res.error).form}</Alert>
          ) : !d ? (
            <Card>
              <SkeletonRows rows={4} />
            </Card>
          ) : d.data.length === 0 ? (
            <Card>
              <EmptyState
                icon={filtered ? Search : FolderKanban}
                title={filtered ? t("work.projects.noMatch") : t("work.projects.empty")}
                description={filtered ? t("work.tasks.noMatchHint") : t("work.projects.emptyHint")}
                action={
                  !filtered &&
                  d.can_create && (
                    <Button variant="primary" onClick={() => setCreating(true)}>
                      <Plus className="size-4" aria-hidden />
                      {t("work.project.new")}
                    </Button>
                  )
                }
              />
            </Card>
          ) : (
            <>
              <ul className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
                {d.data.map((p) => {
                  const pct = progress(p.done_count, p.task_count);
                  const late = isPast(p.due_date) && p.status !== "completed" && p.status !== "cancelled";
                  return (
                    <li key={p.id}>
                      <Card className="relative flex h-full flex-col overflow-hidden p-0 transition-colors hover:border-border-strong">
                        <span className="h-1 w-full" style={{ backgroundColor: p.color }} aria-hidden />
                        <div className="flex flex-1 flex-col p-4">
                          <div className="flex items-start justify-between gap-2">
                            <div className="min-w-0">
                              <p className="font-mono text-[12px] text-ink-subtle">{p.code}</p>
                              <Link href={`/work/project?id=${p.id}`} className="block truncate text-[15px] font-semibold after:absolute after:inset-0">
                                {p.name}
                              </Link>
                              <p className="truncate text-[12.5px] text-ink-muted">{p.customer_name ?? p.owner_name ?? ""}</p>
                            </div>
                            <Badge tone={projectStatusTone[p.status]}>{t(`work.pstatus.${p.status}`)}</Badge>
                          </div>
                          <div className="mt-4">
                            <div className="mb-1.5 flex items-center justify-between text-[12px] text-ink-muted">
                              <span>{t("work.projects.progress", { done: p.done_count, total: p.task_count })}</span>
                              <span className="font-mono tabular-nums">{pct}%</span>
                            </div>
                            <div className="h-1.5 overflow-hidden rounded-full bg-surface-sunken" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100} aria-label={p.name}>
                              <div className="h-full rounded-full" style={{ width: `${pct}%`, backgroundColor: p.color }} />
                            </div>
                          </div>
                          <div className="mt-auto flex flex-wrap items-center gap-x-4 gap-y-1 pt-4 text-[12px] text-ink-subtle">
                            <span className="inline-flex items-center gap-1">
                              <Users className="size-3.5" aria-hidden />
                              {p.member_count}
                            </span>
                            {p.overdue_count > 0 && (
                              <span className="inline-flex items-center gap-1 text-danger">
                                <AlarmClock className="size-3.5" aria-hidden />
                                {t("work.projects.overdue", { n: p.overdue_count })}
                              </span>
                            )}
                            {p.logged_minutes > 0 && <span className="font-mono tabular-nums">{formatMinutes(p.logged_minutes)}</span>}
                            {p.due_date && <span className={late ? "text-danger" : undefined}>{t("work.projects.dueOn", { date: formatDate(new Date(`${p.due_date}T00:00:00`)) })}</span>}
                          </div>
                        </div>
                      </Card>
                    </li>
                  );
                })}
              </ul>
              {d.total > d.per_page && (
                <Card className="mt-3">
                  <Pager page={d.page} perPage={d.per_page} total={d.total} onPage={setPage} />
                </Card>
              )}
            </>
          )}
        </>
      )}
      <ProjectSheet open={creating} project={null} members={members} onClose={() => setCreating(false)} onSaved={(p) => router.push(`/work/project?id=${p.id}`)} />
    </>
  );
}
