import type { BadgeTone } from "@/components/ui/badge";
import type { ApprovalStatus, EntityKey, RunStatus, StepLogStatus, StepType, WorkflowDefinition, WorkflowStep } from "@/lib/api";
import type { MessageKey } from "@/lib/i18n";

/** Step types in the order the builder offers them. */
export const STEP_TYPES: StepType[] = ["create_task", "send_email", "request_approval", "set_fields", "assign_owner", "add_note", "wait", "check"];

export const MAX_STEPS = 25;

export type RecordFieldKind = "text" | "number" | "date" | "choice" | "owner";
export type RecordField = { key: string; kind: RecordFieldKind; choices?: { value: string; label: MessageKey }[] };

const LEAD_STATUS = (["new", "contacted", "qualified", "unqualified", "lost", "converted"] as const).map((v) => ({ value: v, label: `crm.status.${v}` as MessageKey }));
const TASK_STATUS = (["todo", "in_progress", "review", "done"] as const).map((v) => ({ value: v, label: `work.status.${v}` as MessageKey }));
const TASK_PRIORITY = (["low", "medium", "high", "urgent"] as const).map((v) => ({ value: v, label: `work.priority.${v}` as MessageKey }));
const CUSTOMER_STATUS = (["active", "inactive"] as const).map((v) => ({ value: v, label: `crm.customer.${v}` as MessageKey }));
const CUSTOMER_KIND = (["individual", "business"] as const).map((v) => ({ value: v, label: `crm.kind.${v}` as MessageKey }));
const OPP_STATUS = (["open", "won", "lost"] as const).map((v) => ({ value: v, label: `sales.kind.${v}` as MessageKey }));

const owner: RecordField[] = [
  { key: "owner_user_id", kind: "owner" },
  { key: "owner_name", kind: "text" },
];

/** Fields of the record snapshot a workflow sees (mirrors backend `automation::snapshot`). */
export const RECORD_FIELDS: Record<EntityKey, RecordField[]> = {
  lead: [
    { key: "full_name", kind: "text" },
    { key: "company_name", kind: "text" },
    { key: "title", kind: "text" },
    { key: "email", kind: "text" },
    { key: "phone", kind: "text" },
    { key: "status", kind: "choice", choices: LEAD_STATUS },
    { key: "score", kind: "number" },
    { key: "estimated_value", kind: "number" },
    { key: "source", kind: "text" },
    { key: "tags", kind: "text" },
    ...owner,
  ],
  customer: [
    { key: "display_name", kind: "text" },
    { key: "kind", kind: "choice", choices: CUSTOMER_KIND },
    { key: "email", kind: "text" },
    { key: "phone", kind: "text" },
    { key: "status", kind: "choice", choices: CUSTOMER_STATUS },
    { key: "industry", kind: "text" },
    { key: "tags", kind: "text" },
    ...owner,
  ],
  opportunity: [
    { key: "title", kind: "text" },
    { key: "amount", kind: "number" },
    { key: "currency", kind: "text" },
    { key: "probability", kind: "number" },
    { key: "status", kind: "choice", choices: OPP_STATUS },
    { key: "stage", kind: "text" },
    { key: "pipeline", kind: "text" },
    { key: "customer_name", kind: "text" },
    { key: "customer_email", kind: "text" },
    { key: "expected_close_date", kind: "date" },
    ...owner,
  ],
  task: [
    { key: "title", kind: "text" },
    { key: "status", kind: "choice", choices: TASK_STATUS },
    { key: "priority", kind: "choice", choices: TASK_PRIORITY },
    { key: "due_date", kind: "date" },
    { key: "project", kind: "text" },
    ...owner,
  ],
};

/** Built-in fields a "set fields" step may change, with their allowed values. */
export const SETTABLE: Record<EntityKey, RecordField[]> = {
  lead: [{ key: "status", kind: "choice", choices: LEAD_STATUS.filter((c) => c.value !== "converted") }],
  customer: [{ key: "status", kind: "choice", choices: CUSTOMER_STATUS }],
  opportunity: [{ key: "probability", kind: "number" }],
  task: [
    { key: "priority", kind: "choice", choices: TASK_PRIORITY },
    { key: "status", kind: "choice", choices: TASK_STATUS },
  ],
};

/** The field that names a record, used in default texts. */
export const NAME_FIELD: Record<EntityKey, string> = { lead: "full_name", customer: "display_name", opportunity: "title", task: "title" };

export function fieldLabelKey(key: string): MessageKey {
  return `auto.field.${key}` as MessageKey;
}

export function defaultConfig(type: StepType, entity: EntityKey): Record<string, unknown> {
  const name = `{{${NAME_FIELD[entity]}}}`;
  switch (type) {
    case "create_task":
      return { title: `Follow up: ${name}`, assignee: "owner", due_in_days: 1, priority: "medium" };
    case "send_email":
      return { to: "owner", subject: name, body: "" };
    case "set_fields":
      return { values: {} };
    case "assign_owner":
      return { users: [], mode: "round_robin" };
    case "add_note":
      return { body: "" };
    case "wait":
      return { amount: 1, unit: "days" };
    case "check":
      return { conditions: { mode: "all", rules: [] } };
    case "request_approval":
      return { approvers: ["owner_manager"], mode: "any", title: `Approve ${name}`, details: "", expires_in_days: 3 };
  }
}

/** A step id not yet used in `steps`. */
export function newStepId(steps: WorkflowStep[], rand: () => number = Math.random): string {
  const used = new Set(steps.map((s) => s.id));
  for (;;) {
    const id = `s${Math.floor(rand() * 36 ** 5).toString(36).padStart(5, "0")}`;
    if (!used.has(id)) return id;
  }
}

export function insertStep(steps: WorkflowStep[], at: number, step: WorkflowStep): WorkflowStep[] {
  const out = steps.slice();
  out.splice(Math.max(0, Math.min(at, out.length)), 0, step);
  return out;
}

export function moveStep(steps: WorkflowStep[], i: number, dir: -1 | 1): WorkflowStep[] {
  const j = i + dir;
  if (j < 0 || j >= steps.length) return steps;
  const out = steps.slice();
  [out[i], out[j]] = [out[j]!, out[i]!];
  return out;
}

const str = (v: unknown) => (typeof v === "string" ? v.trim() : "");

/** What a step still needs before publishing (a message key), or null. */
export function stepProblem(step: WorkflowStep): MessageKey | null {
  const c = step.config;
  switch (step.type) {
    case "create_task":
      return str(c.title) ? null : "auto.problem.title";
    case "send_email": {
      const to = str(c.to);
      if (!(to === "owner" || to === "record" || /^[^\s@]+@[^\s@]+$/.test(to))) return "auto.problem.to";
      return str(c.subject) && str(c.body) ? null : "auto.problem.message";
    }
    case "set_fields":
      return c.values && typeof c.values === "object" && Object.keys(c.values).length > 0 ? null : "auto.problem.values";
    case "assign_owner":
      return Array.isArray(c.users) && c.users.length > 0 ? null : "auto.problem.users";
    case "add_note":
      return str(c.body) ? null : "auto.problem.body";
    case "wait":
      return typeof c.amount === "number" && c.amount >= 1 ? null : "auto.problem.amount";
    case "check": {
      const rules = (c.conditions as { rules?: unknown[] } | undefined)?.rules;
      return Array.isArray(rules) && rules.length > 0 ? null : "auto.problem.rules";
    }
    case "request_approval":
      if (!(Array.isArray(c.approvers) && c.approvers.length > 0)) return "auto.problem.approvers";
      return str(c.title) ? null : "auto.problem.title";
  }
}

/** Problems that block publishing: no steps, or steps not yet set up. */
export function draftProblems(def: WorkflowDefinition): { stepId: string | null; key: MessageKey }[] {
  const out: { stepId: string | null; key: MessageKey }[] = [];
  if (def.steps.length === 0) out.push({ stepId: null, key: "auto.problem.noSteps" });
  for (const s of def.steps) {
    const p = stepProblem(s);
    if (p) out.push({ stepId: s.id, key: p });
  }
  return out;
}

export const runTone: Record<RunStatus, BadgeTone> = {
  queued: "neutral",
  running: "info",
  waiting: "saffron",
  retrying: "warning",
  succeeded: "success",
  failed: "danger",
  cancelled: "neutral",
};

export const logTone: Record<StepLogStatus, BadgeTone> = { succeeded: "success", failed: "danger", skipped: "neutral", waiting: "saffron" };

/** Unfinished runs can be cancelled; failed ones retried. */
export function isOpen(s: RunStatus): boolean {
  return s === "queued" || s === "running" || s === "waiting" || s === "retrying";
}

/** Insert `{{key}}` at the cursor of a text value. */
export function insertPlaceholder(text: string, key: string, at: number = text.length): string {
  const i = Math.max(0, Math.min(at, text.length));
  return `${text.slice(0, i)}{{${key}}}${text.slice(i)}`;
}

/** Where the test-run picker searches for records, and the field that names them. */
export const RECORD_SEARCH: Record<EntityKey, { path: string; name: string }> = {
  lead: { path: "/api/v1/leads", name: "full_name" },
  customer: { path: "/api/v1/customers", name: "display_name" },
  opportunity: { path: "/api/v1/opportunities", name: "title" },
  task: { path: "/api/v1/tasks", name: "title" },
};

/** Where a record opens in the app. */
export function recordHref(entity: EntityKey, id: string): string {
  return { lead: "/crm/lead", customer: "/crm/customer", opportunity: "/sales/opportunity", task: "/work/task" }[entity] + `?id=${id}`;
}

export type Recipe = { key: string; name: MessageKey; hint: MessageKey; definition: WorkflowDefinition };

const rule = (field: string, op: "eq" | "gte", value: unknown) => ({ field, op, value });

/** Starting points offered when creating a workflow; everything stays editable. */
export const RECIPES: Recipe[] = [
  {
    key: "lead_follow_up",
    name: "auto.recipe.leadFollowUp",
    hint: "auto.recipe.leadFollowUpHint",
    definition: {
      trigger: { entity: "lead", event: "created" },
      conditions: { mode: "all", rules: [] },
      steps: [
        { id: "call", type: "create_task", config: { title: "Call {{full_name}}", assignee: "owner", due_in_days: 0, priority: "high" } },
        { id: "wait", type: "wait", config: { amount: 2, unit: "days" } },
        { id: "still_new", type: "check", config: { conditions: { mode: "all", rules: [rule("status", "eq", "new")] } } },
        { id: "nudge", type: "send_email", config: { to: "owner", subject: "{{full_name}} is still a new lead", body: "Hello {{owner_name}},\n\n{{full_name}} ({{company_name}}) was captured two days ago and has not been contacted yet." } },
      ],
    },
  },
  {
    key: "won_handover",
    name: "auto.recipe.wonHandover",
    hint: "auto.recipe.wonHandoverHint",
    definition: {
      trigger: { entity: "opportunity", event: "won" },
      conditions: { mode: "all", rules: [] },
      steps: [
        { id: "note", type: "add_note", config: { body: "Won {{amount}} {{currency}}. Hand over to delivery." } },
        { id: "kickoff", type: "create_task", config: { title: "Kick-off with {{customer_name}}", assignee: "owner", due_in_days: 3, priority: "medium" } },
      ],
    },
  },
  {
    key: "big_lead_alert",
    name: "auto.recipe.bigLead",
    hint: "auto.recipe.bigLeadHint",
    definition: {
      trigger: { entity: "lead", event: "created" },
      conditions: { mode: "all", rules: [rule("estimated_value", "gte", 100000)] },
      steps: [{ id: "alert", type: "send_email", config: { to: "owner", subject: "Large lead: {{full_name}}", body: "Estimated value {{estimated_value}} {{currency}} from {{company_name}}." } }],
    },
  },
];


export const approvalTone: Record<ApprovalStatus, BadgeTone> = { pending: "saffron", approved: "success", rejected: "danger", expired: "neutral", cancelled: "neutral" };
