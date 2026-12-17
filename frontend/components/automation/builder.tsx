"use client";

import { useMemo, useState, type ReactNode } from "react";
import {
  ArrowDown,
  ArrowUp,
  ChevronDown,
  Filter,
  Hourglass,
  ListPlus,
  Mail,
  PencilLine,
  Plus,
  Stamp,
  StickyNote,
  Trash2,
  TriangleAlert,
  UserRoundCheck,
  type LucideIcon,
} from "lucide-react";

import { ConditionRow, ConditionValue, opsForKind, type ColumnKind } from "@/components/custom/view-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { Condition, CustomField, EntityKey, Member, StepType, WorkflowConditions, WorkflowStep } from "@/lib/api";
import { fieldLabelKey, RECORD_FIELDS, SETTABLE, stepProblem, STEP_TYPES, type RecordField } from "@/lib/automation";
import { cn } from "@/lib/cn";
import { useI18n, type MessageKey } from "@/lib/i18n";

export const STEP_ICON: Record<StepType, LucideIcon> = {
  create_task: ListPlus,
  send_email: Mail,
  set_fields: PencilLine,
  assign_owner: UserRoundCheck,
  add_note: StickyNote,
  wait: Hourglass,
  check: Filter,
  request_approval: Stamp,
};

export type Column = { key: string; label: string; kind: ColumnKind; field?: CustomField };

function pseudoField(key: string, label: string, choices: { value: string; label: string }[]): CustomField {
  return {
    id: key,
    module_id: "",
    key,
    label,
    field_type: "select",
    required: false,
    is_unique: false,
    help_text: null,
    options: { choices },
    position: 0,
    archived_at: null,
    version: 0,
  };
}

function toColumn(f: RecordField, label: string, t: (k: MessageKey) => string): Column {
  switch (f.kind) {
    case "number":
      return { key: f.key, label, kind: "builtin_number" };
    case "date":
      return { key: f.key, label, kind: "builtin_date" };
    case "owner":
      return { key: f.key, label, kind: "builtin_owner" };
    case "choice":
      return { key: f.key, label, kind: "select", field: pseudoField(f.key, label, (f.choices ?? []).map((c) => ({ value: c.value, label: t(c.label) }))) };
    default:
      return { key: f.key, label, kind: "builtin_text" };
  }
}

/** Fields of a record type as condition columns: built-ins, then custom fields as `custom.<key>`. */
export function useRecordColumns(entity: EntityKey, custom: CustomField[]): Column[] {
  const { t } = useI18n();
  return useMemo(
    () => [
      ...RECORD_FIELDS[entity].map((f) => toColumn(f, t(fieldLabelKey(f.key)), t)),
      ...custom
        .filter((f) => !f.archived_at)
        .map((f) => ({ key: `custom.${f.key}`, label: f.label, kind: f.field_type as ColumnKind, field: f })),
    ],
    [entity, custom, t],
  );
}

/** Columns a "set fields" step may change. */
function useSettableColumns(entity: EntityKey, custom: CustomField[]): Column[] {
  const { t } = useI18n();
  return useMemo(
    () => [
      ...SETTABLE[entity].map((f) => toColumn(f, t(fieldLabelKey(f.key)), t)),
      ...custom
        .filter((f) => !f.archived_at && f.field_type !== "formula" && f.field_type !== "relation")
        .map((f) => ({ key: `custom.${f.key}`, label: f.label, kind: f.field_type as ColumnKind, field: f })),
    ],
    [entity, custom, t],
  );
}

export function ConditionsEditor({
  value,
  onChange,
  columns,
  members,
  emptyHint,
}: {
  value: WorkflowConditions;
  onChange: (c: WorkflowConditions) => void;
  columns: Column[];
  members: Member[];
  emptyHint: string;
}) {
  const { t } = useI18n();
  const first = columns[0];
  const add = () => first && onChange({ ...value, rules: [...value.rules, { field: first.key, op: opsForKind(first.kind)[0] ?? "eq", value: null }] });
  return (
    <div className="flex flex-col gap-2.5">
      {value.rules.length > 1 && (
        <div className="flex items-center gap-2 text-[13px] text-ink-muted">
          <span>{t("auto.cond.match")}</span>
          <Select aria-label={t("auto.cond.mode")} value={value.mode} onChange={(e) => onChange({ ...value, mode: e.target.value as "all" | "any" })} className="h-8 w-auto text-[13px]">
            <option value="all">{t("auto.cond.all")}</option>
            <option value="any">{t("auto.cond.any")}</option>
          </Select>
          <span>{t("auto.cond.ofThese")}</span>
        </div>
      )}
      {value.rules.length === 0 ? (
        <p className="text-[13px] text-ink-subtle">{emptyHint}</p>
      ) : (
        <ul className="flex flex-col gap-2">
          {value.rules.map((r, i) => (
            <ConditionRow
              key={i}
              c={r}
              columns={columns}
              members={members}
              onChange={(c: Condition) => onChange({ ...value, rules: value.rules.map((x, j) => (j === i ? c : x)) })}
              onRemove={() => onChange({ ...value, rules: value.rules.filter((_, j) => j !== i) })}
            />
          ))}
        </ul>
      )}
      {value.rules.length < 20 && (
        <div>
          <Button size="sm" variant="ghost" onClick={add}>
            <Plus className="size-4" aria-hidden />
            {t("auto.cond.add")}
          </Button>
        </div>
      )}
    </div>
  );
}

const textarea =
  "w-full resize-y rounded-md border border-border bg-surface-raised px-3 py-2 text-[13.5px] leading-6 outline-none hover:border-border-strong focus:border-accent focus:shadow-[0_0_0_3px_var(--ring)]";

/** "Insert field" picker that appends a `{{placeholder}}`. */
function Placeholders({ columns, onPick, id }: { columns: Column[]; onPick: (key: string) => void; id: string }) {
  const { t } = useI18n();
  return (
    <Select
      id={id}
      aria-label={t("auto.insertField")}
      value=""
      onChange={(e) => {
        if (e.target.value) onPick(e.target.value);
      }}
      className="h-7 w-auto max-w-[180px] text-[12px]"
    >
      <option value="">{t("auto.insertField")}</option>
      {columns
        .filter((c) => c.key !== "owner_user_id")
        .map((c) => (
          <option key={c.key} value={c.key}>
            {c.label}
          </option>
        ))}
    </Select>
  );
}

function TextSetting({
  id,
  label,
  value,
  onChange,
  columns,
  multiline,
  hint,
}: {
  id: string;
  label: string;
  value: string;
  onChange: (v: string) => void;
  columns: Column[];
  multiline?: boolean;
  hint?: string;
}) {
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex items-end justify-between gap-2">
        <label htmlFor={id} className="text-[13px] font-medium">
          {label}
        </label>
        <Placeholders id={`${id}-ph`} columns={columns} onPick={(k) => onChange(`${value}{{${k}}}`)} />
      </div>
      {multiline ? (
        <textarea id={id} rows={4} value={value} onChange={(e) => onChange(e.target.value)} className={textarea} />
      ) : (
        <Input id={id} value={value} onChange={(e) => onChange(e.target.value)} />
      )}
      {hint && <p className="text-[12px] text-ink-subtle">{hint}</p>}
    </div>
  );
}

const s = (v: unknown) => (typeof v === "string" ? v : "");

function StepSettings({
  step,
  onChange,
  entity,
  columns,
  settable,
  members,
}: {
  step: WorkflowStep;
  onChange: (config: Record<string, unknown>) => void;
  entity: EntityKey;
  columns: Column[];
  settable: Column[];
  members: Member[];
}) {
  const { t } = useI18n();
  const c = step.config;
  const set = (k: string, v: unknown) => onChange({ ...c, [k]: v });
  const id = (k: string) => `st-${step.id}-${k}`;
  switch (step.type) {
    case "create_task":
      return (
        <div className="grid gap-3 sm:grid-cols-2">
          <div className="sm:col-span-2">
            <TextSetting id={id("title")} label={t("auto.task.title")} value={s(c.title)} onChange={(v) => set("title", v)} columns={columns} />
          </div>
          <Field label={t("auto.task.assignee")} htmlFor={id("assignee")}>
            <Select id={id("assignee")} value={s(c.assignee)} onChange={(e) => set("assignee", e.target.value || null)}>
              <option value="owner">{t(entity === "task" ? "auto.who.assignee" : "auto.who.owner")}</option>
              <option value="">{t("auto.task.nobody")}</option>
              {members.map((m) => (
                <option key={m.user_id} value={m.user_id}>
                  {m.display_name || m.full_name}
                </option>
              ))}
            </Select>
          </Field>
          <Field label={t("auto.task.priority")} htmlFor={id("priority")}>
            <Select id={id("priority")} value={s(c.priority) || "medium"} onChange={(e) => set("priority", e.target.value)}>
              {(["low", "medium", "high", "urgent"] as const).map((p) => (
                <option key={p} value={p}>
                  {t(`work.priority.${p}`)}
                </option>
              ))}
            </Select>
          </Field>
          <Field label={t("auto.task.due")} htmlFor={id("due")} hint={t("auto.task.dueHint")}>
            <Input
              id={id("due")}
              type="number"
              inputMode="numeric"
              min={0}
              max={365}
              value={typeof c.due_in_days === "number" ? String(c.due_in_days) : ""}
              onChange={(e) => set("due_in_days", e.target.value === "" ? null : Math.max(0, Math.min(365, Math.round(Number(e.target.value)))))}
            />
          </Field>
          <div className="sm:col-span-2">
            <TextSetting id={id("desc")} label={t("auto.task.description")} value={s(c.description)} onChange={(v) => set("description", v)} columns={columns} multiline />
          </div>
        </div>
      );
    case "send_email": {
      const to = s(c.to);
      const custom = to !== "owner" && to !== "record";
      return (
        <div className="grid gap-3">
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label={t("auto.email.to")} htmlFor={id("to")}>
              <Select id={id("to")} value={custom ? "address" : to} onChange={(e) => set("to", e.target.value === "address" ? "" : e.target.value)}>
                <option value="owner">{t(entity === "task" ? "auto.who.assignee" : "auto.who.owner")}</option>
                <option value="record">{t(entity === "opportunity" ? "auto.email.customer" : "auto.email.record")}</option>
                <option value="address">{t("auto.email.address")}</option>
              </Select>
            </Field>
            {custom && (
              <Field label={t("auto.email.addressLabel")} htmlFor={id("addr")}>
                <Input id={id("addr")} type="email" value={to} onChange={(e) => set("to", e.target.value.trim())} />
              </Field>
            )}
          </div>
          <TextSetting id={id("subject")} label={t("auto.email.subject")} value={s(c.subject)} onChange={(v) => set("subject", v)} columns={columns} />
          <TextSetting id={id("body")} label={t("auto.email.body")} value={s(c.body)} onChange={(v) => set("body", v)} columns={columns} multiline />
        </div>
      );
    }
    case "set_fields": {
      const values = (c.values && typeof c.values === "object" ? c.values : {}) as Record<string, unknown>;
      const keys = Object.keys(values);
      const free = settable.filter((x) => !keys.includes(x.key));
      const put = (next: Record<string, unknown>) => set("values", next);
      return (
        <div className="flex flex-col gap-2">
          {keys.length === 0 && <p className="text-[13px] text-ink-subtle">{t("auto.set.empty")}</p>}
          <ul className="flex flex-col gap-2">
            {keys.map((k) => {
              const col = settable.find((x) => x.key === k);
              return (
                <li key={k} className="grid items-center gap-2 rounded-md border border-border p-2.5 sm:grid-cols-[1fr_1.4fr_auto]">
                  <span className="text-[13px] font-medium">{col?.label ?? k}</span>
                  {col ? (
                    <ConditionValue kind={col.kind} field={col.field} op="eq" value={values[k]} onChange={(v) => put({ ...values, [k]: v })} members={members} label={col.label} />
                  ) : (
                    <span className="text-[12.5px] text-danger">{t("auto.set.gone")}</span>
                  )}
                  <Button
                    variant="ghost"
                    size="icon"
                    className="size-8"
                    aria-label={t("auto.set.remove", { field: col?.label ?? k })}
                    onClick={() => {
                      const next = { ...values };
                      delete next[k];
                      put(next);
                    }}
                  >
                    <Trash2 className="size-4" aria-hidden />
                  </Button>
                </li>
              );
            })}
          </ul>
          {free.length > 0 && (
            <Select
              aria-label={t("auto.set.add")}
              value=""
              onChange={(e) => e.target.value && put({ ...values, [e.target.value]: null })}
              className="h-8 w-auto self-start text-[13px]"
            >
              <option value="">{t("auto.set.add")}</option>
              {free.map((x) => (
                <option key={x.key} value={x.key}>
                  {x.label}
                </option>
              ))}
            </Select>
          )}
        </div>
      );
    }
    case "assign_owner": {
      const users = Array.isArray(c.users) ? (c.users as string[]) : [];
      return (
        <div className="flex flex-col gap-3">
          <div role="group" aria-label={t("auto.assign.people")} className="flex flex-wrap gap-1.5">
            {members.map((m) => {
              const on = users.includes(m.user_id);
              return (
                <button
                  key={m.user_id}
                  type="button"
                  aria-pressed={on}
                  onClick={() => set("users", on ? users.filter((u) => u !== m.user_id) : [...users, m.user_id])}
                  className={cn("h-8 rounded-full border px-3 text-[13px] transition-colors", on ? "border-accent bg-accent-soft text-accent" : "border-border text-ink-muted hover:text-ink")}
                >
                  {m.display_name || m.full_name}
                </button>
              );
            })}
            {members.length === 0 && <p className="text-[13px] text-ink-subtle">{t("auto.assign.noMembers")}</p>}
          </div>
          <Field label={t("auto.assign.mode")} htmlFor={id("mode")} className="sm:max-w-xs">
            <Select id={id("mode")} value={s(c.mode) || "round_robin"} onChange={(e) => set("mode", e.target.value)}>
              <option value="round_robin">{t("auto.assign.roundRobin")}</option>
              <option value="first">{t("auto.assign.first")}</option>
            </Select>
          </Field>
        </div>
      );
    }
    case "add_note":
      return <TextSetting id={id("body")} label={t("auto.note.body")} value={s(c.body)} onChange={(v) => set("body", v)} columns={columns} multiline hint={t(entity === "task" ? "auto.note.hintTask" : "auto.note.hint")} />;
    case "wait":
      return (
        <div className="flex flex-wrap items-end gap-2">
          <Field label={t("auto.wait.for")} htmlFor={id("amount")} className="w-28">
            <Input
              id={id("amount")}
              type="number"
              inputMode="numeric"
              min={1}
              value={typeof c.amount === "number" ? String(c.amount) : ""}
              onChange={(e) => set("amount", e.target.value === "" ? null : Math.max(1, Math.round(Number(e.target.value))))}
            />
          </Field>
          <Select aria-label={t("auto.wait.unit")} value={s(c.unit) || "days"} onChange={(e) => set("unit", e.target.value)} className="w-auto">
            <option value="minutes">{t("auto.wait.minutes")}</option>
            <option value="hours">{t("auto.wait.hours")}</option>
            <option value="days">{t("auto.wait.days")}</option>
          </Select>
        </div>
      );
    case "request_approval": {
      const approvers = Array.isArray(c.approvers) ? (c.approvers as string[]) : [];
      const toggle = (v: string) => set("approvers", approvers.includes(v) ? approvers.filter((x) => x !== v) : [...approvers, v]);
      const chip = (v: string, label: string) => {
        const on = approvers.includes(v);
        const n = approvers.indexOf(v);
        return (
          <button
            key={v}
            type="button"
            aria-pressed={on}
            onClick={() => toggle(v)}
            className={cn("flex h-8 items-center gap-1.5 rounded-full border px-3 text-[13px] transition-colors", on ? "border-accent bg-accent-soft text-accent" : "border-border text-ink-muted hover:text-ink")}
          >
            {on && c.mode === "sequence" && <span className="font-mono text-[11px] tabular-nums">{n + 1}</span>}
            {label}
          </button>
        );
      };
      return (
        <div className="flex flex-col gap-3">
          <div>
            <div className="mb-1.5 text-[13px] font-medium">{t("auto.approval.approvers")}</div>
            <div role="group" aria-label={t("auto.approval.approvers")} className="flex flex-wrap gap-1.5">
              {chip("owner_manager", t("auto.approval.ownerManager"))}
              {chip("owner", t(entity === "task" ? "auto.who.assignee" : "auto.who.owner"))}
              {members.map((m) => chip(m.user_id, m.display_name || m.full_name))}
            </div>
            {c.mode === "sequence" && <p className="mt-1.5 text-[12px] text-ink-subtle">{t("auto.approval.orderHint")}</p>}
          </div>
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label={t("auto.approval.mode")} htmlFor={id("mode")}>
              <Select id={id("mode")} value={s(c.mode) || "any"} onChange={(e) => set("mode", e.target.value)}>
                <option value="any">{t("auto.approval.any")}</option>
                <option value="all">{t("auto.approval.all")}</option>
                <option value="sequence">{t("auto.approval.sequence")}</option>
              </Select>
            </Field>
            <Field label={t("auto.approval.expires")} htmlFor={id("exp")} hint={t("auto.approval.expiresHint")}>
              <Input
                id={id("exp")}
                type="number"
                inputMode="numeric"
                min={1}
                max={90}
                value={typeof c.expires_in_days === "number" ? String(c.expires_in_days) : ""}
                onChange={(e) => set("expires_in_days", e.target.value === "" ? null : Math.max(1, Math.min(90, Math.round(Number(e.target.value)))))}
              />
            </Field>
          </div>
          <TextSetting id={id("title")} label={t("auto.approval.title")} value={s(c.title)} onChange={(v) => set("title", v)} columns={columns} />
          <TextSetting id={id("details")} label={t("auto.approval.details")} value={s(c.details)} onChange={(v) => set("details", v)} columns={columns} multiline hint={t("auto.approval.hint")} />
        </div>
      );
    }
    case "check": {
      const cond = (c.conditions ?? { mode: "all", rules: [] }) as WorkflowConditions;
      return <ConditionsEditor value={cond} onChange={(v) => set("conditions", v)} columns={columns} members={members} emptyHint={t("auto.check.empty")} />;
    }
  }
}

export function StepCard({
  step,
  index,
  count,
  entity,
  columns,
  custom,
  members,
  readOnly,
  open,
  onToggle,
  onChange,
  onMove,
  onRemove,
  highlight,
}: {
  step: WorkflowStep;
  index: number;
  count: number;
  entity: EntityKey;
  columns: Column[];
  custom: CustomField[];
  members: Member[];
  readOnly: boolean;
  open: boolean;
  onToggle: () => void;
  onChange: (s: WorkflowStep) => void;
  onMove: (dir: -1 | 1) => void;
  onRemove: () => void;
  highlight?: boolean;
}) {
  const { t } = useI18n();
  const settable = useSettableColumns(entity, custom);
  const Icon = STEP_ICON[step.type];
  const problem = stepProblem(step);
  const bodyId = `step-body-${step.id}`;
  return (
    <div
      className={cn(
        "rounded-lg border bg-surface-raised shadow-card transition-colors",
        highlight ? "border-danger/50" : "border-border",
        step.type === "check" && "border-l-[3px] border-l-info",
        (step.type === "wait" || step.type === "request_approval") && "border-l-[3px] border-l-saffron",
      )}
    >
      <div className="flex items-center gap-3 p-3">
        <span className="grid size-8 shrink-0 place-items-center rounded-md bg-surface-sunken text-ink-muted">
          <Icon className="size-4" aria-hidden />
        </span>
        <button type="button" className="min-w-0 flex-1 text-left" aria-expanded={open} aria-controls={bodyId} onClick={onToggle}>
          <span className="block font-mono text-[10.5px] tracking-wider text-ink-subtle uppercase">{t("auto.step.n", { n: index + 1 })}</span>
          <span className="flex items-center gap-2 truncate text-[14px] font-medium">
            {t(`auto.step.${step.type}` as MessageKey)}
            {problem && (
              <Badge tone="warning">
                <TriangleAlert className="size-3" aria-hidden />
                {t("auto.step.needsSetup")}
              </Badge>
            )}
          </span>
        </button>
        {!readOnly && (
          <div className="flex shrink-0 items-center">
            <Button variant="ghost" size="icon" className="size-8" disabled={index === 0} aria-label={t("auto.step.up")} onClick={() => onMove(-1)}>
              <ArrowUp className="size-4" aria-hidden />
            </Button>
            <Button variant="ghost" size="icon" className="size-8" disabled={index === count - 1} aria-label={t("auto.step.down")} onClick={() => onMove(1)}>
              <ArrowDown className="size-4" aria-hidden />
            </Button>
            <Button variant="ghost" size="icon" className="size-8" aria-label={t("auto.step.remove")} onClick={onRemove}>
              <Trash2 className="size-4" aria-hidden />
            </Button>
          </div>
        )}
        <ChevronDown className={cn("size-4 shrink-0 text-ink-subtle transition-transform", open && "rotate-180")} aria-hidden />
      </div>
      {open && (
        <fieldset id={bodyId} disabled={readOnly} className="border-t border-border p-3 disabled:opacity-80">
          {problem && <p className="mb-3 text-[12.5px] text-warning">{t(problem)}</p>}
          <StepSettings step={step} onChange={(config) => onChange({ ...step, config })} entity={entity} columns={columns} settable={settable} members={members} />
        </fieldset>
      )}
    </div>
  );
}

/** The "+" between steps: pick a step type to insert there. */
export function AddStep({ onAdd, label, compact }: { onAdd: (type: StepType) => void; label: string; compact?: boolean }) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  return (
    <div className="flex flex-col items-center">
      <span className="h-3 w-px bg-border-strong" aria-hidden />
      {open ? (
        <div className="w-full rounded-lg border border-dashed border-border-strong bg-surface-sunken p-2">
          <ul className="grid grid-cols-2 gap-1 sm:grid-cols-4" aria-label={label}>
            {STEP_TYPES.map((type) => {
              const Icon = STEP_ICON[type];
              return (
                <li key={type}>
                  <button
                    type="button"
                    onClick={() => {
                      setOpen(false);
                      onAdd(type);
                    }}
                    className="flex w-full items-center gap-2 rounded-md px-2 py-2 text-left text-[12.5px] hover:bg-surface-raised"
                  >
                    <Icon className="size-4 shrink-0 text-ink-muted" aria-hidden />
                    {t(`auto.step.${type}` as MessageKey)}
                  </button>
                </li>
              );
            })}
          </ul>
          <div className="mt-1 text-right">
            <Button size="sm" variant="ghost" onClick={() => setOpen(false)}>
              {t("auto.cancel")}
            </Button>
          </div>
        </div>
      ) : (
        <button
          type="button"
          aria-label={label}
          onClick={() => setOpen(true)}
          className={cn(
            "grid place-items-center rounded-full border border-border bg-surface-raised text-ink-muted shadow-card transition-colors hover:border-accent hover:text-accent",
            compact ? "size-7" : "h-8 gap-1.5 px-3 text-[13px]",
          )}
        >
          {compact ? (
            <Plus className="size-3.5" aria-hidden />
          ) : (
            <span className="flex items-center gap-1.5">
              <Plus className="size-3.5" aria-hidden />
              {label}
            </span>
          )}
        </button>
      )}
      <span className="h-3 w-px bg-border-strong" aria-hidden />
    </div>
  );
}

/** A labelled block of the builder canvas (trigger, conditions). */
export function CanvasBlock({ icon: Icon, eyebrow, title, children, tone = "accent" }: { icon: LucideIcon; eyebrow: string; title: string; children: ReactNode; tone?: "accent" | "info" }) {
  return (
    <section className="rounded-lg border border-border bg-surface-raised shadow-card">
      <header className="flex items-center gap-3 border-b border-border p-3">
        <span className={cn("grid size-8 shrink-0 place-items-center rounded-md", tone === "accent" ? "bg-accent-soft text-accent" : "bg-info-soft text-info")}>
          <Icon className="size-4" aria-hidden />
        </span>
        <div className="min-w-0">
          <div className="font-mono text-[10.5px] tracking-wider text-ink-subtle uppercase">{eyebrow}</div>
          <h2 className="truncate text-[14px] font-medium">{title}</h2>
        </div>
      </header>
      <div className="p-3">{children}</div>
    </section>
  );
}
