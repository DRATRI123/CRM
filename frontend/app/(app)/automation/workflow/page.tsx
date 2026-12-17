"use client";

import { Suspense, useCallback, useEffect, useMemo, useState } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowLeft, FlaskConical, ListFilter, Pause, Play, RefreshCw, Rocket, Save, Search, Trash2, Zap } from "lucide-react";

import { AddStep, CanvasBlock, ConditionsEditor, StepCard, useRecordColumns } from "@/components/automation/builder";
import { RunBadge, StateBadge, triggerText } from "@/components/automation/meta";
import { Pager } from "@/components/crm/pager";
import { useMembers } from "@/components/crm/hooks";
import { ENTITY_META, useEntityFields } from "@/components/custom/entity-fields";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { Tabs } from "@/components/ui/tabs";
import type { EntityKey, StepType, TestRunResult, WorkflowDefinition, WorkflowDetail, WorkflowRunPage, WorkflowStep } from "@/lib/api";
import { defaultConfig, draftProblems, insertStep, MAX_STEPS, moveStep, newStepId, RECORD_SEARCH } from "@/lib/automation";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { actionError, toFormErrors } from "@/lib/form";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

type Tab = "build" | "runs" | "versions";

export default function WorkflowPage() {
  return (
    <Suspense>
      <WorkflowScreen />
    </Suspense>
  );
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

function WorkflowScreen() {
  const { t } = useI18n();
  const router = useRouter();
  const id = useSearchParams().get("id") ?? "";
  const { api, active, can } = useCompany();
  const allowed = can("automation.workflows.view");
  const fetcher = useCallback(() => api<WorkflowDetail>(`/api/v1/workflows/${id}`), [api, id]);
  const res = useResource(active && allowed && id ? fetcher : null);
  const w = res.data;
  const [tab, setTab] = useState<Tab>("build");
  const [draft, setDraft] = useState<WorkflowDefinition | null>(null);
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string>();
  const [notice, setNotice] = useState<string>();
  const [deleting, setDeleting] = useState(false);
  const [testing, setTesting] = useState(false);
  const [showProblems, setShowProblems] = useState(false);

  // Load the server's draft into the editor whenever a fresh copy arrives.
  useEffect(() => {
    if (!w) return;
    setDraft(w.definition);
    setName(w.name);
    setDescription(w.description ?? "");
  }, [w]);

  const dirty = !!w && !!draft && (!same(draft, w.definition) || name.trim() !== w.name || (description.trim() || null) !== w.description);
  const readOnly = !w?.can_manage;
  const problems = draft ? draftProblems(draft) : [];

  useEffect(() => {
    if (!dirty) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [dirty]);

  const run = async (label: string, fn: () => Promise<WorkflowDetail | void>, done?: string) => {
    setBusy(label);
    setError(undefined);
    setNotice(undefined);
    try {
      const next = await fn();
      if (next) res.setData(() => next);
      if (done) setNotice(done);
    } catch (e) {
      setError(actionError(e, t("auto.error")));
    } finally {
      setBusy(null);
    }
  };

  const save = async (): Promise<WorkflowDetail> => {
    if (!w || !draft) throw new Error("not loaded");
    return api<WorkflowDetail>(`/api/v1/workflows/${w.id}`, {
      method: "PATCH",
      body: { version: w.version, name: name.trim(), description: description.trim() || null, definition: draft },
    });
  };

  const publish = () =>
    run(
      "publish",
      async () => {
        if (problems.length) {
          setShowProblems(true);
          throw new Error(t("auto.publish.blocked"));
        }
        const saved = dirty ? await save() : w!;
        return api<WorkflowDetail>(`/api/v1/workflows/${saved.id}/publish`, { method: "POST", body: { version: saved.version } });
      },
      t("auto.publish.done"),
    );

  const setActive = (on: boolean) =>
    run(on ? "resume" : "pause", () => api<WorkflowDetail>(`/api/v1/workflows/${w!.id}/activate`, { method: "POST", body: { version: w!.version, active: on } }), on ? t("auto.resumed") : t("auto.paused"));

  const remove = async () => {
    setBusy("delete");
    try {
      await api(`/api/v1/workflows/${w!.id}`, { method: "DELETE" });
      router.push("/automation");
    } catch (e) {
      setError(actionError(e, t("auto.error")));
      setDeleting(false);
      setBusy(null);
    }
  };

  if (!allowed) return <Alert tone="info">{t("auto.noAccess")}</Alert>;
  if (res.error) return <Alert tone="danger">{toFormErrors(res.error).form}</Alert>;
  if (!w || !draft)
    return (
      <Card>
        <SkeletonRows rows={5} />
      </Card>
    );

  return (
    <>
      <div className="mb-5">
        <Link href="/automation" className="mb-3 inline-flex items-center gap-1.5 text-[13px] text-ink-muted hover:text-ink">
          <ArrowLeft className="size-4" aria-hidden />
          {t("nav.automation")}
        </Link>
        <div className="flex flex-wrap items-start gap-x-4 gap-y-3">
          <div className="min-w-0 flex-1 basis-64">
            <div className="flex flex-wrap items-center gap-2">
              <h1 className="truncate text-[22px] font-semibold tracking-[-0.015em]">{w.name}</h1>
              <StateBadge w={w} />
              {w.published_version !== null && (w.has_draft_changes || dirty) && <Badge tone="info">{t("auto.state.changes")}</Badge>}
            </div>
            <p className="mt-0.5 text-[13px] text-ink-muted">
              {triggerText(t, w.definition.trigger.entity, w.definition.trigger.event, w.definition.trigger.field)}
              {w.runs_as && <> · {t("auto.runsAs", { name: w.runs_as })}</>}
            </p>
          </div>
          {w.can_manage && (
            <div className="flex flex-wrap items-center gap-2">
              {w.published_version !== null && w.is_active && (
                <Button size="sm" onClick={() => setTesting(true)}>
                  <FlaskConical className="size-4" aria-hidden />
                  {t("auto.test")}
                </Button>
              )}
              {w.published_version !== null &&
                (w.is_active ? (
                  <Button size="sm" loading={busy === "pause"} onClick={() => setActive(false)}>
                    <Pause className="size-4" aria-hidden />
                    {t("auto.pause")}
                  </Button>
                ) : (
                  <Button size="sm" loading={busy === "resume"} onClick={() => setActive(true)}>
                    <Play className="size-4" aria-hidden />
                    {t("auto.resume")}
                  </Button>
                ))}
              <Button size="sm" disabled={!dirty} loading={busy === "save"} onClick={() => run("save", save, t("auto.saved"))}>
                <Save className="size-4" aria-hidden />
                {t("auto.saveDraft")}
              </Button>
              <Button size="sm" variant="primary" disabled={!dirty && !w.has_draft_changes} loading={busy === "publish"} onClick={publish}>
                <Rocket className="size-4" aria-hidden />
                {w.published_version === null ? t("auto.publish") : t("auto.publishChanges")}
              </Button>
            </div>
          )}
        </div>
      </div>
      <div className="mb-4 flex flex-col gap-2">
        {error && <Alert tone="danger">{error}</Alert>}
        {notice && <Alert tone="success">{notice}</Alert>}
        {showProblems && problems.length > 0 && (
          <Alert tone="info">
            <p className="font-medium">{t("auto.publish.fix")}</p>
            <ul className="mt-1 list-disc pl-4">
              {problems.map((p, i) => {
                const n = draft.steps.findIndex((s) => s.id === p.stepId);
                return <li key={i}>{n >= 0 ? `${t("auto.step.n", { n: n + 1 })}: ${t(p.key)}` : t(p.key)}</li>;
              })}
            </ul>
          </Alert>
        )}
      </div>
      <Tabs
        className="mb-4"
        label={t("auto.tabs")}
        value={tab}
        onChange={setTab}
        items={[
          { key: "build", label: t("auto.tab.build") },
          { key: "runs", label: t("auto.tab.runs"), count: w.runs_failed },
          { key: "versions", label: t("auto.tab.versions") },
        ]}
      />
      {tab === "build" && (
        <Canvas
          draft={draft}
          setDraft={setDraft}
          readOnly={readOnly}
          highlight={showProblems ? new Set(problems.map((p) => p.stepId ?? "")) : new Set()}
          name={name}
          setName={setName}
          description={description}
          setDescription={setDescription}
          catalog={w.catalog}
          onDelete={() => setDeleting(true)}
        />
      )}
      {tab === "runs" && <Runs workflowId={w.id} />}
      {tab === "versions" && <Versions w={w} />}
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        onConfirm={remove}
        busy={busy === "delete"}
        title={t("auto.delete.title", { name: w.name })}
        description={t("auto.delete.body")}
        confirmLabel={t("auto.delete")}
      />
      {testing && <TestDialog w={w} onClose={() => setTesting(false)} />}
    </>
  );
}

function Canvas({
  draft,
  setDraft,
  readOnly,
  highlight,
  name,
  setName,
  description,
  setDescription,
  catalog,
  onDelete,
}: {
  draft: WorkflowDefinition;
  setDraft: (d: WorkflowDefinition) => void;
  readOnly: boolean;
  highlight: Set<string>;
  name: string;
  setName: (s: string) => void;
  description: string;
  setDescription: (s: string) => void;
  catalog: WorkflowDetail["catalog"];
  onDelete: () => void;
}) {
  const { t } = useI18n();
  const entity = draft.trigger.entity;
  const fieldsDef = useEntityFields(entity);
  const custom = useMemo(() => fieldsDef?.fields ?? [], [fieldsDef]);
  const columns = useRecordColumns(entity, custom);
  const { members } = useMembers();
  const [open, setOpen] = useState<Set<string>>(() => new Set(draft.steps.length <= 3 ? draft.steps.map((s) => s.id) : []));
  const events = catalog.entities.find((e) => e.entity === entity)?.events ?? [];
  const toggle = (id: string) => setOpen((o) => new Set(o.has(id) ? [...o].filter((x) => x !== id) : [...o, id]));
  const setSteps = (steps: WorkflowStep[]) => setDraft({ ...draft, steps });
  const add = (at: number, type: StepType) => {
    const step = { id: newStepId(draft.steps), type, config: defaultConfig(type, entity) };
    setSteps(insertStep(draft.steps, at, step));
    setOpen((o) => new Set([...o, step.id]));
  };
  const what = t(`auto.entity.${entity}` as MessageKey);

  return (
    <div className="grid gap-6 lg:grid-cols-[minmax(0,1fr)_280px]">
      <div className="mx-auto w-full max-w-[720px]">
        <fieldset disabled={readOnly} className="contents">
          <CanvasBlock icon={Zap} eyebrow={t("auto.block.when")} title={triggerText(t, entity, draft.trigger.event, draft.trigger.field)}>
            <div className="grid gap-3 sm:grid-cols-2">
              <Field label={t("auto.trigger.record")} htmlFor="tr-entity" hint={t("auto.trigger.recordHint")}>
                <Select
                  id="tr-entity"
                  value={entity}
                  onChange={(e) => {
                    const next = e.target.value as EntityKey;
                    setDraft({ trigger: { entity: next, event: "created" }, conditions: { mode: "all", rules: [] }, steps: draft.steps.filter((s) => s.type !== "set_fields" && s.type !== "check") });
                  }}
                >
                  {catalog.entities.map((e) => (
                    <option key={e.entity} value={e.entity}>
                      {t(ENTITY_META[e.entity].label)}
                    </option>
                  ))}
                </Select>
              </Field>
              <Field label={t("auto.trigger.event")} htmlFor="tr-event">
                <Select id="tr-event" value={draft.trigger.event} onChange={(e) => setDraft({ ...draft, trigger: { entity, event: e.target.value } })}>
                  {events.map((ev) => (
                    <option key={ev} value={ev}>
                      {t(`auto.event.${ev}` as MessageKey, { what })}
                    </option>
                  ))}
                </Select>
              </Field>
              {draft.trigger.event === "updated" && (
                <Field label={t("auto.trigger.field")} htmlFor="tr-field" className="sm:col-span-2">
                  <Select
                    id="tr-field"
                    value={draft.trigger.field ?? ""}
                    onChange={(e) => setDraft({ ...draft, trigger: { entity, event: "updated", ...(e.target.value ? { field: e.target.value } : {}) } })}
                  >
                    <option value="">{t("auto.trigger.anyField")}</option>
                    {columns
                      .filter((c) => !["owner_name", "score", "stage", "pipeline", "customer_name", "customer_email", "source", "project"].includes(c.key))
                      .map((c) => (
                        <option key={c.key} value={c.key}>
                          {c.label}
                        </option>
                      ))}
                  </Select>
                </Field>
              )}
            </div>
          </CanvasBlock>
          <div className="flex justify-center" aria-hidden>
            <span className="h-5 w-px bg-border-strong" />
          </div>
          <CanvasBlock icon={ListFilter} tone="info" eyebrow={t("auto.block.if")} title={draft.conditions.rules.length ? t("auto.cond.count", { n: draft.conditions.rules.length }) : t("auto.cond.always")}>
            <ConditionsEditor value={draft.conditions} onChange={(conditions) => setDraft({ ...draft, conditions })} columns={columns} members={members} emptyHint={t("auto.cond.emptyHint")} />
          </CanvasBlock>
        </fieldset>
        <ol className="flex flex-col" aria-label={t("auto.block.then")}>
          {!readOnly && draft.steps.length < MAX_STEPS && <AddStep onAdd={(type) => add(0, type)} label={draft.steps.length ? t("auto.addStepHere") : t("auto.addStep")} compact={draft.steps.length > 0} />}
          {readOnly && <span className="mx-auto h-5 w-px bg-border-strong" aria-hidden />}
          {draft.steps.map((s, i) => (
            <li key={s.id}>
              <StepCard
                step={s}
                index={i}
                count={draft.steps.length}
                entity={entity}
                columns={columns}
                custom={custom}
                members={members}
                readOnly={readOnly}
                open={open.has(s.id)}
                onToggle={() => toggle(s.id)}
                onChange={(next) => setSteps(draft.steps.map((x) => (x.id === s.id ? next : x)))}
                onMove={(dir) => setSteps(moveStep(draft.steps, i, dir))}
                onRemove={() => setSteps(draft.steps.filter((x) => x.id !== s.id))}
                highlight={highlight.has(s.id)}
              />
              {!readOnly && draft.steps.length < MAX_STEPS ? (
                <AddStep onAdd={(type) => add(i + 1, type)} label={i === draft.steps.length - 1 ? t("auto.addStep") : t("auto.addStepHere")} compact={i < draft.steps.length - 1} />
              ) : (
                i < draft.steps.length - 1 && <span className="mx-auto block h-5 w-px bg-border-strong" aria-hidden />
              )}
            </li>
          ))}
        </ol>
        {draft.steps.length === 0 && readOnly && <p className="mt-2 text-center text-[13px] text-ink-subtle">{t("auto.noSteps")}</p>}
        <div className="mt-2 flex justify-center">
          <span className="rounded-full border border-border bg-surface-sunken px-3 py-1 font-mono text-[11px] tracking-wider text-ink-subtle uppercase">{t("auto.block.end")}</span>
        </div>
      </div>
      <aside className="flex flex-col gap-4">
        <Card className="p-4">
          <fieldset disabled={readOnly} className="flex flex-col gap-3">
            <Field label={t("auto.name")} htmlFor="wf-name">
              <Input id="wf-name" value={name} maxLength={120} onChange={(e) => setName(e.target.value)} />
            </Field>
            <Field label={t("auto.description")} htmlFor="wf-desc">
              <textarea
                id="wf-desc"
                rows={3}
                maxLength={500}
                value={description}
                onChange={(e) => setDescription(e.target.value)}
                className="w-full resize-y rounded-md border border-border bg-surface-raised px-3 py-2 text-[13.5px] leading-6 outline-none focus:border-accent focus:shadow-[0_0_0_3px_var(--ring)]"
              />
            </Field>
          </fieldset>
        </Card>
        <Card className="p-4 text-[12.5px] leading-5 text-ink-muted">
          <h2 className="mb-1.5 text-[13px] font-semibold text-ink">{t("auto.help.title")}</h2>
          <p>{t("auto.help.placeholders")}</p>
          <p className="mt-2">{t("auto.help.loops")}</p>
          <p className="mt-2">{t("auto.help.versions")}</p>
        </Card>
        {!readOnly && (
          <Button variant="ghost" className="self-start text-danger" onClick={onDelete}>
            <Trash2 className="size-4" aria-hidden />
            {t("auto.delete")}
          </Button>
        )}
      </aside>
    </div>
  );
}

const RUN_FILTERS = ["", "failed", "waiting", "retrying", "succeeded", "cancelled"] as const;

function Runs({ workflowId }: { workflowId: string }) {
  const { t, formatRelative } = useI18n();
  const { api } = useCompany();
  const [page, setPage] = useState(1);
  const [status, setStatus] = useState<string>("");
  const fetcher = useCallback(() => api<WorkflowRunPage>(`/api/v1/workflows/${workflowId}/runs${query({ page, status: status || null, per_page: 25 })}`), [api, workflowId, page, status]);
  const res = useResource(fetcher);
  const d = res.data;
  const live = d?.data.some((r) => r.status === "queued" || r.status === "running");
  const { reload } = res;
  // Follow runs that are still moving.
  useEffect(() => {
    if (!live) return;
    const h = window.setInterval(() => void reload(), 3000);
    return () => window.clearInterval(h);
  }, [live, reload]);

  return (
    <Card className="overflow-hidden">
      <div className="flex flex-wrap items-center gap-2 border-b border-border p-3">
        <Select
          aria-label={t("auto.runs.filter")}
          value={status}
          onChange={(e) => {
            setStatus(e.target.value);
            setPage(1);
          }}
          className="h-8 w-auto text-[13px]"
        >
          {RUN_FILTERS.map((f) => (
            <option key={f} value={f}>
              {f ? t(`auto.run.${f}` as MessageKey) : t("auto.runs.all")}
            </option>
          ))}
        </Select>
        <Button size="sm" variant="ghost" className="ml-auto" onClick={() => void reload()} aria-label={t("auto.runs.refresh")}>
          <RefreshCw className="size-4" aria-hidden />
        </Button>
      </div>
      {res.error ? (
        <div className="p-4">
          <Alert tone="danger">{toFormErrors(res.error).form}</Alert>
        </div>
      ) : !d ? (
        <SkeletonRows rows={4} />
      ) : d.data.length === 0 ? (
        <EmptyState icon={Zap} title={t("auto.runs.empty")} description={t("auto.runs.emptyHint")} />
      ) : (
        <>
          <ul className="divide-y divide-border">
            {d.data.map((r) => (
              <li key={r.id} className="relative flex flex-wrap items-center gap-x-4 gap-y-1 px-4 py-3 hover:bg-surface-sunken/60">
                <RunBadge status={r.status} />
                <div className="min-w-0 flex-1 basis-48">
                  <Link href={`/automation/run?id=${r.id}`} className="block truncate text-[13.5px] font-medium after:absolute after:inset-0">
                    {r.record_label || t(ENTITY_META[r.record_type].label)}
                  </Link>
                  <p className="truncate text-[12px] text-ink-muted">
                    {r.event === "test" ? t("auto.run.testRun") : t(`auto.event.${r.event}` as MessageKey, { what: t(`auto.entity.${r.record_type}` as MessageKey) })}
                    {r.last_error && r.status !== "succeeded" && <span className="text-danger"> · {r.last_error}</span>}
                  </p>
                </div>
                <span className="font-mono text-[12px] text-ink-subtle tabular-nums">{t("auto.run.progress", { done: Math.min(r.next_step, r.step_count), total: r.step_count })}</span>
                <span className="w-24 text-right text-[12px] text-ink-subtle">{formatRelative(new Date(r.created_at))}</span>
              </li>
            ))}
          </ul>
          <div className="border-t border-border p-3">
            <Pager page={d.page} perPage={d.per_page} total={d.total} onPage={setPage} />
          </div>
        </>
      )}
    </Card>
  );
}

function Versions({ w }: { w: WorkflowDetail }) {
  const { t, formatDateTime } = useI18n();
  if (w.versions.length === 0)
    return (
      <Card>
        <EmptyState icon={Rocket} title={t("auto.versions.empty")} description={t("auto.versions.emptyHint")} />
      </Card>
    );
  return (
    <Card className="overflow-hidden">
      <ol className="divide-y divide-border">
        {w.versions.map((v) => (
          <li key={v.number} className="flex flex-wrap items-center gap-3 px-4 py-3">
            <span className="font-mono text-[13px] font-semibold">v{v.number}</span>
            {v.number === w.published_version && <Badge tone={w.is_active ? "success" : "warning"}>{w.is_active ? t("auto.versions.live") : t("auto.state.paused")}</Badge>}
            <span className="text-[13px] text-ink-muted">{t("auto.versions.by", { name: v.published_by ?? "—", when: formatDateTime(new Date(v.published_at)) })}</span>
          </li>
        ))}
      </ol>
    </Card>
  );
}

type Hit = { id: string; label: string };

function TestDialog({ w, onClose }: { w: WorkflowDetail; onClose: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const router = useRouter();
  const entity = (w.published ?? w.definition).trigger.entity;
  const search = RECORD_SEARCH[entity];
  const [q, setQ] = useState("");
  const [hits, setHits] = useState<Hit[] | null>(null);
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    const h = window.setTimeout(async () => {
      try {
        const r = await api<{ data: Record<string, unknown>[] }>(`${search.path}${query({ q: q.trim() || null, status: "all", per_page: 8 })}`);
        if (live) setHits(r.data.map((x) => ({ id: String(x.id), label: String(x[search.name] ?? "—") })));
      } catch (e) {
        if (live) setError(actionError(e, t("auto.error")));
      }
    }, 250);
    return () => {
      live = false;
      window.clearTimeout(h);
    };
  }, [api, q, search, t]);

  const start = async (record: Hit) => {
    setBusy(record.id);
    setError(undefined);
    try {
      const r = await api<TestRunResult>(`/api/v1/workflows/${w.id}/test`, { method: "POST", body: { record_id: record.id } });
      router.push(`/automation/run?id=${r.run_id}${r.conditions_met ? "" : "&unmatched=1"}`);
    } catch (e) {
      setError(actionError(e, t("auto.error")));
      setBusy(null);
    }
  };

  return (
    <Dialog open onClose={onClose} title={t("auto.test.title")} description={t("auto.test.hint", { what: t(`auto.entity.${entity}` as MessageKey) })}>
      <div className="flex flex-col gap-3 p-5">
        {error && <Alert tone="danger">{error}</Alert>}
        <div className="relative">
          <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
          <Input aria-label={t("auto.test.search")} placeholder={t("auto.test.search")} value={q} onChange={(e) => setQ(e.target.value)} className="pl-9" autoFocus />
        </div>
        {hits === null ? (
          <SkeletonRows rows={3} />
        ) : hits.length === 0 ? (
          <p className="py-4 text-center text-[13px] text-ink-subtle">{t("auto.test.none")}</p>
        ) : (
          <ul className="flex max-h-72 flex-col gap-1 overflow-y-auto">
            {hits.map((h) => (
              <li key={h.id}>
                <Button variant="ghost" className="w-full justify-start" loading={busy === h.id} disabled={!!busy} onClick={() => start(h)}>
                  <span className="truncate">{h.label}</span>
                </Button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </Dialog>
  );
}
