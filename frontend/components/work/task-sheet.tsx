"use client";

import { useState, type FormEvent } from "react";

import { CustomFieldsSection, useCustomForm, useEntityFields } from "@/components/custom/entity-fields";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { Member, Project, Recurrence, RecurrenceFreq, Task, TaskDetail, TaskPriority, TaskSaved, TaskStatus } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { formatMinutes, parseDuration, TASK_PRIORITIES, TASK_STATUSES } from "@/lib/work";

import { useProjectDetail } from "./hooks";

type Form = {
  title: string;
  project_id: string;
  milestone_id: string;
  status: TaskStatus;
  priority: TaskPriority;
  assignee: string;
  start_date: string;
  due_date: string;
  estimate: string;
  repeat: "" | RecurrenceFreq;
  interval: string;
  until: string;
  description: string;
};

const NONE = "__none__";

export type TaskPreset = { project_id?: string; status?: TaskStatus; due_date?: string; milestone_id?: string };

/** Create a task (optionally pre-filled), or edit one. */
export function TaskSheet({
  open,
  task,
  preset,
  projects,
  members,
  onClose,
  onSaved,
}: {
  open: boolean;
  task: Task | null;
  preset?: TaskPreset;
  projects: Project[];
  members: Member[];
  onClose: () => void;
  onSaved: (t: TaskDetail, nextTaskId: string | null) => void;
}) {
  const { t } = useI18n();
  const { me } = useAuth();
  const { api, can } = useCompany();
  const myId = me?.user.id ?? "";
  const initial = (): Form => ({
    title: task?.title ?? "",
    project_id: task?.project_id ?? preset?.project_id ?? "",
    milestone_id: task?.milestone_id ?? preset?.milestone_id ?? "",
    status: task?.status ?? preset?.status ?? "todo",
    priority: task?.priority ?? "medium",
    assignee: task ? (task.assignee_user_id ?? NONE) : myId,
    start_date: task?.start_date ?? "",
    due_date: task?.due_date ?? preset?.due_date ?? "",
    estimate: task?.estimate_minutes ? formatMinutes(task.estimate_minutes) : "",
    repeat: task?.recurrence?.freq ?? "",
    interval: String(task?.recurrence?.interval ?? 1),
    until: task?.recurrence?.until ?? "",
    description: task?.description ?? "",
  });
  const [form, setForm] = useState<Form>(initial);
  const [key, setKey] = useState<string>();
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const fieldsDef = useEntityFields("task");
  const custom = useCustomForm(fieldsDef);
  const k = open ? (task ? `${task.id}:${task.version}` : `new:${preset?.project_id ?? ""}:${preset?.status ?? ""}:${preset?.due_date ?? ""}`) : undefined;
  if (k !== key) {
    setKey(k);
    custom.reset(task ?? null);
    setForm(initial());
    setErrors({ fields: {} });
  }
  const project = useProjectDetail(open && form.project_id ? form.project_id : null);
  const set = <F extends keyof Form>(f: F, v: Form[F]) => setForm((x) => ({ ...x, [f]: v }));
  const err = (f: string, label: string) => fieldMessage(label, errors.fields[f]);

  // People who can be given the task: the project's members, else colleagues.
  const people: { id: string; name: string }[] = form.project_id
    ? (project.data?.members ?? []).map((m) => ({ id: m.user_id, name: m.name }))
    : members.map((m) => ({ id: m.user_id, name: m.display_name || m.full_name }));
  if (myId && !people.some((p) => p.id === myId)) people.unshift({ id: myId, name: me?.user.display_name || me?.user.full_name || t("work.task.me") });
  if (task?.assignee_user_id && !people.some((p) => p.id === task.assignee_user_id)) people.push({ id: task.assignee_user_id, name: task.assignee_name ?? "—" });
  const canAssignOthers = can("work.tasks.assign");
  const assigneeOptions = canAssignOthers ? people : people.filter((p) => p.id === myId || p.id === task?.assignee_user_id);
  const creatable = projects.filter((p) => p.can_create_tasks && (p.status === "active" || p.status === "planned" || p.id === form.project_id));
  const milestones = (project.data?.milestones ?? []).filter((m) => !m.completed_at || m.id === form.milestone_id);

  const recurrence = (): Recurrence | null => {
    if (!form.repeat) return null;
    return { freq: form.repeat, interval: Math.max(1, Number(form.interval) || 1), until: form.until || null };
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const estimate = form.estimate.trim() ? parseDuration(form.estimate) : null;
    if (form.estimate.trim() && estimate === null) {
      setErrors({ fields: { estimate_minutes: t("work.field.estimateInvalid") } });
      return;
    }
    setBusy(true);
    setErrors({ fields: {} });
    try {
      let saved: TaskSaved;
      if (task) {
        saved = await api<TaskSaved>(`/api/v1/tasks/${task.id}`, {
          method: "PATCH",
          body: {
            version: task.version,
            title: form.title,
            description: form.description || null,
            priority: form.priority,
            start_date: form.start_date || null,
            due_date: form.due_date || null,
            estimate_minutes: estimate,
            milestone_id: form.milestone_id || null,
            recurrence: recurrence(),
            custom: custom.patch(),
          },
        });
        const want = form.assignee === NONE ? null : form.assignee;
        if (want !== task.assignee_user_id) {
          const moved = await api<Task>(`/api/v1/tasks/${task.id}/assign`, {
            method: "POST",
            body: { version: saved.version, assignee_user_id: want },
          });
          saved = { ...saved, ...moved };
        }
      } else {
        const created = await api<TaskDetail>("/api/v1/tasks", {
          method: "POST",
          body: {
            title: form.title,
            project_id: form.project_id || undefined,
            milestone_id: form.milestone_id || undefined,
            status: form.status,
            priority: form.priority,
            start_date: form.start_date || undefined,
            due_date: form.due_date || undefined,
            estimate_minutes: estimate ?? undefined,
            recurrence: recurrence() ?? undefined,
            description: form.description || undefined,
            assignee_user_id: form.assignee === NONE ? null : form.assignee || undefined,
            custom: custom.patch(),
          },
        });
        saved = { ...created, next_task_id: null };
      }
      onSaved(saved, saved.next_task_id);
      onClose();
    } catch (ex) {
      setErrors(toFormErrors(ex));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={onClose}
      side
      title={task ? t("work.task.edit") : t("work.task.new")}
      description={task ? (task.key ?? undefined) : t("work.task.newHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="task-form" variant="primary" loading={busy}>
            {task ? t("common.save") : t("work.task.create")}
          </Button>
        </>
      }
    >
      <form id="task-form" onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-2">
        {errors.form && (
          <div className="sm:col-span-2">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        <Field label={t("work.field.title")} htmlFor="t-title" error={err("title", t("work.field.title"))} className="sm:col-span-2">
          <Input id="t-title" value={form.title} onChange={(e) => set("title", e.target.value)} autoFocus autoComplete="off" invalid={!!errors.fields.title} />
        </Field>
        {!task && (
          <Field label={t("work.field.project")} htmlFor="t-project" error={err("project_id", t("work.field.project"))} className="sm:col-span-2">
            <Select
              id="t-project"
              value={form.project_id}
              onChange={(e) => setForm((x) => ({ ...x, project_id: e.target.value, milestone_id: "", assignee: myId }))}
            >
              <option value="">{t("work.field.personal")}</option>
              {creatable.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.code} · {p.name}
                </option>
              ))}
            </Select>
          </Field>
        )}
        {form.project_id && milestones.length > 0 && (
          <Field label={t("work.field.milestone")} htmlFor="t-ms" error={err("milestone_id", t("work.field.milestone"))} className="sm:col-span-2">
            <Select id="t-ms" value={form.milestone_id} onChange={(e) => set("milestone_id", e.target.value)}>
              <option value="">{t("work.field.noMilestone")}</option>
              {milestones.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.name} · {m.due_date}
                </option>
              ))}
            </Select>
          </Field>
        )}
        {!task && (
          <Field label={t("work.field.status")} htmlFor="t-status">
            <Select id="t-status" value={form.status} onChange={(e) => set("status", e.target.value as TaskStatus)}>
              {TASK_STATUSES.filter((s) => s !== "done").map((s) => (
                <option key={s} value={s}>
                  {t(`work.status.${s}`)}
                </option>
              ))}
            </Select>
          </Field>
        )}
        <Field label={t("work.field.priority")} htmlFor="t-priority">
          <Select id="t-priority" value={form.priority} onChange={(e) => set("priority", e.target.value as TaskPriority)}>
            {TASK_PRIORITIES.map((p) => (
              <option key={p} value={p}>
                {t(`work.priority.${p}`)}
              </option>
            ))}
          </Select>
        </Field>
        <Field label={t("work.field.assignee")} htmlFor="t-assignee" error={err("assignee_user_id", t("work.field.assignee"))} className={task ? "" : "sm:col-span-2"}>
          <Select id="t-assignee" value={form.assignee} onChange={(e) => set("assignee", e.target.value)}>
            <option value={NONE}>{t("work.task.unassigned")}</option>
            {assigneeOptions.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
                {p.id === myId ? ` (${t("work.task.me")})` : ""}
              </option>
            ))}
          </Select>
        </Field>
        <Field label={t("work.field.start")} htmlFor="t-start" error={err("start_date", t("work.field.start"))}>
          <Input id="t-start" type="date" value={form.start_date} onChange={(e) => set("start_date", e.target.value)} />
        </Field>
        <Field label={t("work.field.due")} htmlFor="t-due" error={err("due_date", t("work.field.due"))}>
          <Input id="t-due" type="date" value={form.due_date} onChange={(e) => set("due_date", e.target.value)} invalid={!!errors.fields.due_date} />
        </Field>
        <Field label={t("work.field.estimate")} htmlFor="t-est" error={errors.fields.estimate_minutes} hint={t("work.field.estimateHint")}>
          <Input id="t-est" value={form.estimate} onChange={(e) => set("estimate", e.target.value)} placeholder="1h 30m" className="font-mono" invalid={!!errors.fields.estimate_minutes} />
        </Field>
        <Field label={t("work.field.repeat")} htmlFor="t-repeat" error={err("recurrence", t("work.field.repeat"))}>
          <Select id="t-repeat" value={form.repeat} onChange={(e) => set("repeat", e.target.value as Form["repeat"])}>
            <option value="">{t("work.repeat.none")}</option>
            <option value="daily">{t("work.repeat.daily")}</option>
            <option value="weekly">{t("work.repeat.weekly")}</option>
            <option value="monthly">{t("work.repeat.monthly")}</option>
          </Select>
        </Field>
        {form.repeat && (
          <>
            <Field label={t("work.field.every")} htmlFor="t-int" hint={t(`work.repeat.unit.${form.repeat}`)}>
              <Input id="t-int" type="number" min={1} max={365} value={form.interval} onChange={(e) => set("interval", e.target.value)} className="font-mono" />
            </Field>
            <Field label={t("work.field.until")} htmlFor="t-until" hint={t("work.field.untilHint")}>
              <Input id="t-until" type="date" value={form.until} onChange={(e) => set("until", e.target.value)} />
            </Field>
            {!form.due_date && (
              <p className="text-[12.5px] text-ink-subtle sm:col-span-2">{t("work.repeat.needsDue")}</p>
            )}
          </>
        )}
        <Field label={t("work.field.description")} htmlFor="t-desc" error={err("description", t("work.field.description"))} className="sm:col-span-2">
          <textarea
            id="t-desc"
            rows={5}
            value={form.description}
            onChange={(e) => set("description", e.target.value)}
            className="w-full resize-y rounded-md border border-border bg-surface-raised px-3 py-2 text-[13.5px] leading-6 outline-none focus:border-accent focus:ring-2 focus:ring-accent/20"
          />
        </Field>
        <div className="sm:col-span-2">
          <CustomFieldsSection def={fieldsDef} form={custom} errors={errors.fields} members={members} idPrefix="t-cf" />
        </div>
      </form>
    </Dialog>
  );
}
