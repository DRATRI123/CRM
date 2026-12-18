/**
 * Typed client for the core API. Every non-2xx response is converted into an
 * `ApiError` carrying the server's stable error `code` and `request_id`.
 */

/**
 * Where the API lives. Empty means the same origin as the web app (production behind one domain,
 * see infra/production); unset falls back to the local development server.
 */
export const API_URL = process.env.NEXT_PUBLIC_API_URL ?? "http://localhost:8080";

/** The API's absolute address, for showing to people (examples, error messages). */
export function apiBase(): string {
  return API_URL || (typeof window === "undefined" ? "" : window.location.origin);
}

export type ErrorCode =
  | "bad_request"
  | "validation_failed"
  | "unauthenticated"
  | "forbidden"
  | "not_found"
  | "conflict"
  | "rate_limited"
  | "unavailable"
  | "internal"
  | "network";

export class ApiError extends Error {
  constructor(
    public readonly status: number,
    public readonly code: ErrorCode,
    message: string,
    public readonly requestId?: string,
    public readonly details?: unknown,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

type Envelope = { error?: { code?: string; message?: string; request_id?: string; details?: unknown } };

export async function parseError(res: Response): Promise<ApiError> {
  let body: Envelope = {};
  try {
    body = (await res.json()) as Envelope;
  } catch {
    /* non-JSON error body */
  }
  const e = body.error ?? {};
  return new ApiError(
    res.status,
    (e.code as ErrorCode | undefined) ?? (res.status >= 500 ? "internal" : "bad_request"),
    e.message ?? res.statusText ?? "Request failed",
    e.request_id ?? res.headers.get("x-request-id") ?? undefined,
    e.details,
  );
}

export type RequestOptions = {
  method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
  body?: unknown;
  /** Active company; sent as X-Company-Id. */
  companyId?: string;
  /** Access token; sent as Authorization: Bearer. */
  accessToken?: string;
  /** Add the anti-CSRF header required by cookie-authenticated endpoints. */
  csrf?: boolean;
  signal?: AbortSignal;
  fetchImpl?: typeof fetch;
  /** `blob` returns the raw body (downloads such as CSV exports). */
  responseType?: "json" | "blob";
  /** Send a file as the raw body (uploads); its name goes in `x-file-name`. */
  file?: Blob & { name?: string };
  /** Extra request headers (e.g. Idempotency-Key). */
  headers?: Record<string, string>;
  /**
   * This write may wait on the device while offline (when offline use is on):
   * `label` describes it in the list of changes to sync; `base` is the record
   * as the person saw it, for merging an edit with newer changes.
   */
  offline?: { label: string; base?: object };
};

export async function apiRequest<T>(path: string, opts: RequestOptions = {}): Promise<T> {
  const headers: Record<string, string> = { Accept: "application/json" };
  if (opts.body !== undefined) headers["Content-Type"] = "application/json";
  if (opts.file) {
    headers["Content-Type"] = "application/octet-stream";
    headers["X-File-Name"] = encodeURIComponent(opts.file.name ?? "file");
  }
  if (opts.companyId) headers["X-Company-Id"] = opts.companyId;
  if (opts.accessToken) headers["Authorization"] = `Bearer ${opts.accessToken}`;
  if (opts.csrf) headers["X-CSRF-Protection"] = "1";
  Object.assign(headers, opts.headers);
  const doFetch = opts.fetchImpl ?? fetch;
  let res: Response;
  try {
    res = await doFetch(`${API_URL}${path}`, {
      method: opts.method ?? "GET",
      headers,
      body: opts.file ?? (opts.body === undefined ? undefined : JSON.stringify(opts.body)),
      credentials: "include",
      signal: opts.signal,
    });
  } catch (err) {
    if (err instanceof DOMException && err.name === "AbortError") throw err;
    throw new ApiError(0, "network", "Cannot reach the server");
  }
  if (!res.ok) throw await parseError(res);
  if (res.status === 204) return undefined as T;
  if (res.status === 202) {
    // Accepted: some endpoints describe what was queued, others send nothing.
    const text = await res.text();
    return (text ? JSON.parse(text) : undefined) as T;
  }
  if (opts.responseType === "blob") return (await res.blob()) as T;
  return (await res.json()) as T;
}

/* ---- Response types (mirror backend OpenAPI schemas) ---- */

export type HealthStatus = { status: "ok" | "unavailable"; database?: "ok" | "unreachable" };
export type Meta = { name: string; version: string; api_version: string; locales: string[] };
export type PermissionAction =
  | "view"
  | "create"
  | "edit"
  | "delete"
  | "approve"
  | "export"
  | "assign"
  | "share"
  | "manage"
  | "configure";
export type Permission = {
  key: string;
  module: string;
  resource: string;
  action: PermissionAction;
  description: string;
  is_sensitive: boolean;
};

export async function fetchReadiness(signal?: AbortSignal): Promise<HealthStatus> {
  // Readiness returns 503 with a body when degraded; surface that as data, not an exception.
  const res = await fetch(`${API_URL}/health/ready`, { signal, cache: "no-store" });
  if (res.status === 200 || res.status === 503) return (await res.json()) as HealthStatus;
  throw await parseError(res);
}

/* ---- Auth & account ---- */

export type UserProfile = {
  id: string;
  email: string;
  full_name: string;
  display_name: string | null;
  phone: string | null;
  avatar_url: string | null;
  locale: "en" | "gu" | "hi";
  timezone: string;
  mfa_enabled: boolean;
  is_platform_admin: boolean;
  created_at: string;
};
export type MembershipSummary = {
  company_id: string;
  company_name: string;
  company_slug: string;
  logo_url: string | null;
  brand_color: string | null;
  is_owner: boolean;
  job_title: string | null;
};
export type Me = { user: UserProfile; companies: MembershipSummary[] };
export type AccessToken = { access_token: string; token_type: "Bearer"; expires_in: number };
export type LoginResponse =
  | ({ status: "authenticated"; user: UserProfile } & AccessToken)
  | { status: "mfa_required"; mfa_token: string; expires_in: number };
export type SessionInfo = {
  id: string;
  user_agent: string | null;
  ip_address: string | null;
  created_at: string;
  last_seen_at: string;
  expires_at: string;
  current: boolean;
};
export type LoginEvent = {
  id: string;
  success: boolean;
  failure_reason: string | null;
  ip_address: string | null;
  user_agent: string | null;
  occurred_at: string;
};
export type TotpEnrollment = { secret: string; otpauth_url: string; qr_png_base64: string };

/* ---- Companies & organisation ---- */

export type Scope = "own" | "team" | "department" | "branch" | "company";
export type MyAccess = {
  company_id: string;
  membership_id: string;
  is_owner: boolean;
  branch_id: string | null;
  department_id: string | null;
  permissions: { key: string; scopes: Scope[] }[];
};
export type CreatedCompany = { id: string; name: string; slug: string };
export type OwnedCompany = {
  company_id: string;
  name: string;
  slug: string;
  logo_url: string | null;
  brand_color: string | null;
  created_at: string;
  members: number;
  branches: number;
  departments: number;
  pending_invitations: number;
};
export type Address = Partial<Record<"line1" | "line2" | "city" | "state" | "postal_code" | "country", string>>;
export type CompanyProfile = {
  id: string;
  name: string;
  legal_name: string | null;
  slug: string;
  registration_number: string | null;
  tax_id: string | null;
  email: string | null;
  phone: string | null;
  website: string | null;
  logo_url: string | null;
  brand_color: string | null;
  timezone: string;
  currency: string;
  locale: "en" | "gu" | "hi";
  address: Address;
  audit_retention_days: number;
  status: string;
  created_at: string;
  version: number;
};
export type Branch = {
  id: string;
  name: string;
  code: string;
  is_headquarters: boolean;
  email: string | null;
  phone: string | null;
  timezone: string | null;
  address: Address;
  status: "active" | "inactive";
  member_count: number;
  department_count: number;
  created_at: string;
  version: number;
};
export type Department = {
  id: string;
  name: string;
  code: string;
  branch_id: string | null;
  branch_name: string | null;
  parent_id: string | null;
  member_count: number;
  created_at: string;
  version: number;
};
export type RoleAssignment = {
  role_id: string;
  role_name?: string | null;
  branch_id?: string | null;
  department_id?: string | null;
};
export type Member = {
  id: string;
  user_id: string;
  full_name: string;
  display_name: string | null;
  email: string;
  avatar_url: string | null;
  status: "active" | "suspended" | "left";
  is_owner: boolean;
  job_title: string | null;
  employee_code: string | null;
  branch_id: string | null;
  branch_name: string | null;
  department_id: string | null;
  department_name: string | null;
  reports_to_id: string | null;
  reports_to_name: string | null;
  joined_on: string | null;
  roles: RoleAssignment[];
  version: number;
};
export type Role = {
  id: string;
  name: string;
  description: string | null;
  template_key: string | null;
  is_system: boolean;
  member_count: number;
  permission_count: number;
  assignable: boolean;
};
export type Invitation = {
  id: string;
  email: string;
  role_id: string | null;
  role_name: string | null;
  branch_id: string | null;
  branch_name: string | null;
  department_id: string | null;
  department_name: string | null;
  job_title: string | null;
  status: "pending" | "accepted" | "revoked" | "expired";
  invited_by_name: string | null;
  expires_at: string;
  created_at: string;
  accepted_at: string | null;
};
export type InvitationPreview = {
  company_name: string;
  company_logo_url: string | null;
  email: string;
  inviter_name: string | null;
  status: Invitation["status"];
  expires_at: string;
};
export type AuditEntry = {
  id: string;
  action: string;
  resource_type: string;
  resource_id: string | null;
  actor_user_id: string | null;
  actor_name: string | null;
  actor_type: "user" | "system" | "service";
  changes: Record<string, unknown>;
  ip_address: string | null;
  request_id: string | null;
  occurred_at: string;
};

// --- Phase 4: roles & HR -----------------------------------------------------
export type PermissionDef = {
  key: string;
  module: string;
  resource: string;
  action: string;
  description: string;
  is_sensitive: boolean;
};
export type RoleGrant = { key: string; scope: Scope };
export type RoleDetail = {
  id: string;
  name: string;
  description: string | null;
  template_key: string | null;
  is_system: boolean;
  locked: boolean;
  editable: boolean;
  permissions: RoleGrant[];
  version: number;
};
export type EmergencyContact = { name: string; relationship: string | null; phone: string };
export type EmploymentType = "full_time" | "part_time" | "contract" | "intern";
export type EmployeeProfile = {
  membership_id: string;
  user_id: string;
  full_name: string;
  email: string;
  avatar_url: string | null;
  status: string;
  job_title: string | null;
  employee_code: string | null;
  branch_name: string | null;
  department_name: string | null;
  reports_to_name: string | null;
  joined_on: string | null;
  date_of_birth: string | null;
  gender: "female" | "male" | "other" | "undisclosed" | null;
  phone: string | null;
  personal_email: string | null;
  address: Address;
  emergency_contacts: EmergencyContact[];
  employment_type: EmploymentType;
  probation_ends_on: string | null;
  shift_id: string | null;
  shift_name: string | null;
  version: number;
  can_edit_personal: boolean;
  can_edit_employment: boolean;
  can_view_salary: boolean;
  can_edit_salary: boolean;
};
export type Compensation = {
  id: string;
  effective_from: string;
  amount: string;
  currency: string;
  frequency: "monthly" | "annual" | "hourly";
  note: string | null;
  recorded_by_name: string | null;
  created_at: string;
};
export type Shift = {
  id: string;
  name: string;
  start_time: string;
  end_time: string;
  grace_minutes: number;
  weekly_off: number[];
  is_default: boolean;
  member_count: number;
  version: number;
};
export type Holiday = {
  id: string;
  on_date: string;
  name: string;
  branch_id: string | null;
  branch_name: string | null;
  is_optional: boolean;
};
export type AttendanceRecord = {
  id: string;
  membership_id: string;
  full_name: string;
  work_date: string;
  check_in: string | null;
  check_out: string | null;
  is_late: boolean;
  source: "self" | "manual";
  note: string | null;
  worked_minutes: number | null;
  version: number;
};
export type AttendanceToday = {
  work_date: string;
  record: AttendanceRecord | null;
  shift: { name: string; start_time: string; end_time: string; grace_minutes: number } | null;
  is_day_off: boolean;
  holiday: string | null;
};
export type MonthSummary = {
  membership_id: string;
  year: number;
  month: number;
  working_days: number;
  present_days: number;
  late_days: number;
  worked_minutes: number;
};
export type LeaveType = {
  id: string;
  name: string;
  code: string;
  annual_allowance: number | null;
  is_paid: boolean;
  color: string;
  is_active: boolean;
  version: number;
};
export type LeaveBalance = {
  leave_type_id: string;
  name: string;
  code: string;
  color: string;
  is_paid: boolean;
  annual_allowance: number | null;
  used: number;
  pending: number;
  available: number | null;
};
export type LeaveStatus = "pending" | "approved" | "rejected" | "cancelled";
export type LeaveRequest = {
  id: string;
  membership_id: string;
  full_name: string;
  user_id: string;
  leave_type_id: string;
  leave_type_name: string;
  leave_type_color: string;
  start_date: string;
  end_date: string;
  half_day: boolean;
  days: number;
  reason: string | null;
  status: LeaveStatus;
  decided_by_name: string | null;
  decided_at: string | null;
  decision_note: string | null;
  created_at: string;
  version: number;
  can_decide: boolean;
  can_cancel: boolean;
};

// ---- CRM (Phase 5) ----
export type LeadStatus = "new" | "contacted" | "qualified" | "unqualified" | "lost" | "converted";
export type LeadSource = { id: string; name: string; is_active: boolean; sort_order: number; lead_count: number };
export type Lead = {
  id: string;
  full_name: string;
  company_name: string | null;
  title: string | null;
  email: string | null;
  phone: string | null;
  source_id: string | null;
  source_name: string | null;
  status: LeadStatus;
  score: number;
  estimated_value: string | null;
  currency: string | null;
  tags: string[];
  address: Address;
  description: string | null;
  lost_reason: string | null;
  owner_user_id: string | null;
  owner_name: string | null;
  branch_id: string | null;
  branch_name: string | null;
  department_id: string | null;
  converted_customer_id: string | null;
  converted_at: string | null;
  last_activity_at: string | null;
  /** Custom field values by key. */
  custom_data: RecordData;
  /** Labels of linked people, customers and records (single-record responses). */
  custom_refs?: Record<string, RefLabel>;
  created_at: string;
  updated_at: string;
  version: number;
  can_edit: boolean;
  can_assign: boolean;
  can_delete: boolean;
};
export type Paged<T> = { data: T[]; total: number; page: number; per_page: number };
export type CustomerKind = "individual" | "business";
export type Customer = {
  id: string;
  kind: CustomerKind;
  display_name: string;
  legal_name: string | null;
  email: string | null;
  phone: string | null;
  website: string | null;
  tax_id: string | null;
  industry: string | null;
  status: "active" | "inactive";
  tags: string[];
  source_id: string | null;
  source_name: string | null;
  lead_id: string | null;
  owner_user_id: string | null;
  owner_name: string | null;
  branch_id: string | null;
  branch_name: string | null;
  department_id: string | null;
  primary_contact: string | null;
  city: string | null;
  last_activity_at: string | null;
  /** Custom field values by key. */
  custom_data: RecordData;
  /** Labels of linked people, customers and records (single-record responses). */
  custom_refs?: Record<string, RefLabel>;
  created_at: string;
  updated_at: string;
  version: number;
  can_edit: boolean;
  can_assign: boolean;
  can_delete: boolean;
};
export type Contact = { id: string; full_name: string; title: string | null; email: string | null; phone: string | null; is_primary: boolean; version: number };
export type AddressLabel = "billing" | "shipping" | "office" | "home" | "other";
export type CustomerAddress = { id: string; label: AddressLabel; address: Address; is_default: boolean; version: number };
export type CustomerDetail = Customer & {
  contacts: Contact[];
  addresses: CustomerAddress[];
  leads: { id: string; full_name: string; converted_at: string | null }[];
};
export type ActivityKind = "note" | "call" | "meeting" | "email" | "system";
export type Activity = {
  id: string;
  kind: ActivityKind;
  body: string;
  event: string | null;
  data: Record<string, unknown>;
  occurred_at: string;
  author_user_id: string | null;
  author_name: string | null;
  lead_id: string | null;
  customer_id: string | null;
  opportunity_id: string | null;
  edited: boolean;
  version: number;
  can_edit: boolean;
  can_delete: boolean;
};
export type Duplicate = { kind: "lead" | "customer"; id: string; name: string; matched_on: string; owner_name: string | null; can_open: boolean };
export type SegmentCriteria = {
  kind?: CustomerKind;
  status?: "active" | "inactive";
  tags_any?: string[];
  tags_all?: string[];
  source_id?: string;
  owner_user_id?: string;
  city?: string;
  created_after?: string;
  inactive_days?: number;
};
export type Segment = {
  id: string;
  name: string;
  description: string | null;
  criteria: SegmentCriteria;
  color: string;
  customer_count: number;
  created_by_name: string | null;
  updated_at: string;
  version: number;
};
export type CrmSummary = {
  leads_by_status: { status: LeadStatus; count: number }[];
  open_leads: number;
  open_pipeline_value: string;
  currency: string;
  converted_last_30_days: number;
  customers: number;
  new_customers_last_30_days: number;
  can_view_leads: boolean;
  can_view_customers: boolean;
};

// ---- Sales -----------------------------------------------------------------
export type StageKind = "open" | "won" | "lost";
export type OpportunityStatus = StageKind;
export type Stage = {
  id: string;
  pipeline_id: string;
  name: string;
  kind: StageKind;
  probability: number;
  sort_order: number;
  opportunity_count: number;
  version: number;
};
export type Pipeline = { id: string; name: string; is_default: boolean; is_active: boolean; sort_order: number; version: number; stages: Stage[] };
export type Opportunity = {
  id: string;
  title: string;
  customer_id: string | null;
  customer_name: string | null;
  lead_id: string | null;
  lead_name: string | null;
  pipeline_id: string;
  pipeline_name: string;
  stage_id: string;
  stage_name: string;
  status: OpportunityStatus;
  amount: string;
  currency: string;
  probability: number;
  weighted_amount: string;
  expected_close_date: string | null;
  closed_at: string | null;
  lost_reason: string | null;
  description: string | null;
  position: number;
  owner_user_id: string | null;
  owner_name: string | null;
  branch_id: string | null;
  department_id: string | null;
  last_activity_at: string | null;
  /** Custom field values by key. */
  custom_data: RecordData;
  /** Labels of linked people, customers and records (single-record responses). */
  custom_refs?: Record<string, RefLabel>;
  created_at: string;
  updated_at: string;
  version: number;
  can_edit: boolean;
  can_assign: boolean;
  can_delete: boolean;
};
export type BoardColumn = { stage_id: string; count: number; total: string; weighted: string; items: Opportunity[] };
export type Board = { pipeline: Pipeline; currency: string; columns: BoardColumn[]; can_create: boolean };
export type Line = {
  id: string;
  position: number;
  description: string;
  quantity: string;
  unit: string | null;
  unit_price: string;
  discount_pct: string;
  tax_pct: string;
  gross: string;
  net: string;
  tax: string;
  amount: string;
};
export type LineInput = { description: string; quantity: string; unit?: string; unit_price: string; discount_pct?: string; tax_pct?: string };
export type BillTo = {
  name: string;
  tax_id: string | null;
  email: string | null;
  phone: string | null;
  address: { label: string; address: Address } | null;
};
export type QuotationStatus = "draft" | "sent" | "accepted" | "declined";
export type Quotation = {
  id: string;
  number: string;
  customer_id: string;
  customer_name: string;
  opportunity_id: string | null;
  opportunity_title: string | null;
  status: QuotationStatus;
  expired: boolean;
  issue_date: string;
  valid_until: string;
  currency: string;
  subtotal: string;
  discount_total: string;
  tax_total: string;
  total: string;
  notes: string | null;
  terms: string | null;
  sent_at: string | null;
  decided_at: string | null;
  order_id: string | null;
  order_number: string | null;
  owner_user_id: string | null;
  owner_name: string | null;
  created_at: string;
  updated_at: string;
  version: number;
  can_edit: boolean;
  can_delete: boolean;
  can_convert: boolean;
};
export type QuotationDetail = Quotation & { lines: Line[]; bill_to: BillTo };
export type OrderStatus = "confirmed" | "fulfilled" | "cancelled";
export type SalesOrder = {
  id: string;
  number: string;
  customer_id: string;
  customer_name: string;
  quotation_id: string | null;
  quotation_number: string | null;
  opportunity_id: string | null;
  opportunity_title: string | null;
  status: OrderStatus;
  order_date: string;
  delivery_date: string | null;
  currency: string;
  subtotal: string;
  discount_total: string;
  tax_total: string;
  total: string;
  notes: string | null;
  fulfilled_at: string | null;
  cancelled_at: string | null;
  cancel_reason: string | null;
  owner_user_id: string | null;
  owner_name: string | null;
  created_at: string;
  version: number;
  can_edit: boolean;
};
export type SalesOrderDetail = SalesOrder & { lines: Line[]; bill_to: BillTo };
export type OrderCreated = { order_id: string; number: string };
export type SalesTarget = {
  id: string;
  user_id: string;
  user_name: string;
  period_start: string;
  period_end: string;
  amount: string;
  currency: string;
  commission_rate: string;
  note: string | null;
  achieved: string;
  achieved_pct: string;
  commission: string;
  orders_count: number;
  won_count: number;
  version: number;
  can_manage: boolean;
};
export type TargetList = { from: string; to: string; data: SalesTarget[]; can_manage: boolean };
export type SalesSummary = {
  currency: string;
  period_start: string;
  period_end: string;
  can_view_opportunities: boolean;
  can_view_quotes: boolean;
  can_view_orders: boolean;
  open_count: number;
  open_value: string;
  weighted_value: string;
  won_count: number;
  won_value: string;
  lost_count: number;
  quotes_awaiting: number;
  quotes_awaiting_value: string;
  orders_count: number;
  orders_value: string;
  closing_soon: {
    id: string;
    title: string;
    customer_name: string | null;
    stage_name: string;
    amount: string;
    currency: string;
    probability: number;
    expected_close_date: string | null;
  }[];
};

// ---------------------------------------------------------------------------
// Work: projects, tasks and time (Phase 6b)
// ---------------------------------------------------------------------------

export type ProjectStatus = "planned" | "active" | "on_hold" | "completed" | "cancelled";
export type TaskStatus = "todo" | "in_progress" | "review" | "done";
export type TaskPriority = "low" | "medium" | "high" | "urgent";
export type RecurrenceFreq = "daily" | "weekly" | "monthly";
export type Recurrence = { freq: RecurrenceFreq; interval: number; until?: string | null };

export type Project = {
  id: string;
  code: string;
  name: string;
  description: string | null;
  customer_id: string | null;
  customer_name: string | null;
  status: ProjectStatus;
  start_date: string | null;
  due_date: string | null;
  color: string;
  owner_user_id: string | null;
  owner_name: string | null;
  branch_id: string | null;
  department_id: string | null;
  member_count: number;
  task_count: number;
  done_count: number;
  overdue_count: number;
  logged_minutes: number;
  created_at: string;
  updated_at: string;
  version: number;
  is_member: boolean;
  can_edit: boolean;
  can_delete: boolean;
  can_create_tasks: boolean;
};
export type ProjectPage = { data: Project[]; total: number; page: number; per_page: number; can_create: boolean };
export type ProjectMember = { user_id: string; name: string; job_title: string | null; open_tasks: number; added_at: string };
export type Milestone = {
  id: string;
  project_id: string;
  name: string;
  due_date: string;
  completed_at: string | null;
  task_count: number;
  done_count: number;
  version: number;
};
export type ProjectDetail = Project & { members: ProjectMember[]; milestones: Milestone[] };

export type Task = {
  id: string;
  project_id: string | null;
  project_name: string | null;
  project_color: string | null;
  number: number | null;
  key: string | null;
  milestone_id: string | null;
  milestone_name: string | null;
  title: string;
  description: string | null;
  status: TaskStatus;
  priority: TaskPriority;
  start_date: string | null;
  due_date: string | null;
  estimate_minutes: number | null;
  logged_minutes: number;
  position: number;
  completed_at: string | null;
  recurrence: Recurrence | null;
  recurrence_parent_id: string | null;
  assignee_user_id: string | null;
  assignee_name: string | null;
  branch_id: string | null;
  department_id: string | null;
  created_by: string | null;
  created_by_name: string | null;
  checklist_total: number;
  checklist_done: number;
  comment_count: number;
  blocked: boolean;
  /** Custom field values by key. */
  custom_data: RecordData;
  /** Labels of linked people, customers and records (single-record responses). */
  custom_refs?: Record<string, RefLabel>;
  created_at: string;
  updated_at: string;
  version: number;
  can_edit: boolean;
};
export type TaskPage = { data: Task[]; total: number; page: number; per_page: number };
export type TaskColumn = { status: TaskStatus; count: number; items: Task[] };
export type TaskBoard = { columns: TaskColumn[]; can_create: boolean };
export type TaskLink = { id: string; key: string | null; title: string; status: TaskStatus };
export type ChecklistItem = { id: string; body: string; done: boolean; sort_order: number };
export type TaskComment = {
  id: string;
  author_user_id: string;
  author_name: string;
  body: string;
  created_at: string;
  edited_at: string | null;
  can_delete: boolean;
};
export type TimeEntry = {
  id: string;
  task_id: string;
  task_key: string | null;
  task_title: string;
  project_id: string | null;
  project_name: string | null;
  project_color: string | null;
  user_id: string;
  user_name: string;
  started_at: string;
  ended_at: string | null;
  minutes: number;
  running: boolean;
  note: string | null;
  version: number;
  can_edit: boolean;
};
export type TaskDetail = Task & {
  depends_on: TaskLink[];
  blocking: TaskLink[];
  checklist: ChecklistItem[];
  comments: TaskComment[];
  time_entries: TimeEntry[];
};
export type TaskSaved = TaskDetail & { next_task_id: string | null };
export type MovedTask = Task & { next_task_id: string | null };
export type TimelineTask = {
  id: string;
  key: string;
  title: string;
  status: TaskStatus;
  priority: TaskPriority;
  start_date: string | null;
  due_date: string | null;
  milestone_id: string | null;
  assignee_user_id: string | null;
  assignee_name: string | null;
  version: number;
  can_edit: boolean;
};
export type Timeline = { project: Project; tasks: TimelineTask[]; dependencies: { task_id: string; depends_on_id: string }[]; milestones: Milestone[] };
export type TimeSheet = { from: string; to: string; data: TimeEntry[]; total_minutes: number; can_view_others: boolean };
export type UpcomingTask = {
  id: string;
  key: string | null;
  title: string;
  status: TaskStatus;
  priority: TaskPriority;
  due_date: string | null;
  project_name: string | null;
  project_color: string | null;
};
export type WorkSummary = {
  today: string;
  open_count: number;
  overdue_count: number;
  due_today: number;
  due_this_week: number;
  done_this_week: number;
  logged_minutes_this_week: number;
  active_projects: number;
  upcoming: UpcomingTask[];
  running_timer: TimeEntry | null;
};

// ---------------------------------------------------------------------------
// No-code modules (Phase 7a)
// ---------------------------------------------------------------------------
export type FieldType =
  | "text"
  | "textarea"
  | "number"
  | "currency"
  | "percent"
  | "date"
  | "datetime"
  | "boolean"
  | "select"
  | "multi_select"
  | "email"
  | "phone"
  | "url"
  | "user"
  | "relation"
  | "formula";
export type ConditionOp = "eq" | "neq" | "contains" | "not_contains" | "gt" | "gte" | "lt" | "lte" | "empty" | "not_empty" | "in";
export type Condition = { field: string; op: ConditionOp; value?: unknown };
export type Choice = { value: string; label: string; color?: string };
export type FieldOptions = {
  choices?: Choice[];
  decimals?: number;
  currency?: string;
  min?: number;
  max?: number;
  max_length?: number;
  formula?: string;
  target?: "customer" | "module";
  module_id?: string;
  visible_if?: Condition;
};
export type CustomField = {
  id: string;
  module_id: string;
  key: string;
  label: string;
  field_type: FieldType;
  required: boolean;
  is_unique: boolean;
  help_text: string | null;
  options: FieldOptions;
  position: number;
  archived_at: string | null;
  version: number;
};
export type LayoutSection = { title: string | null; columns: 1 | 2; fields: string[] };
export type CustomModule = {
  id: string;
  key: string;
  name: string;
  plural_name: string;
  description: string | null;
  icon: string;
  color: string;
  number_prefix: string;
  title_field_key: string | null;
  layout: LayoutSection[];
  is_active: boolean;
  /** Set on the hidden module holding a built-in record type's custom fields. */
  entity: EntityKey | null;
  field_count: number;
  record_count: number;
  created_at: string;
  updated_at: string;
  version: number;
};
export type EntityKey = "lead" | "customer" | "opportunity" | "task";
export type EntitySummary = { entity: EntityKey; field_count: number };
export type ModuleList = { data: CustomModule[]; entities: EntitySummary[]; can_manage: boolean };
/** A built-in record type's custom fields and form layout. */
export type EntityFields = { entity: EntityKey; fields: CustomField[]; layout: LayoutSection[]; can_manage: boolean };
export type ModuleDetail = CustomModule & { fields: CustomField[]; can_manage: boolean; can_create: boolean };
export type RecordData = Record<string, unknown>;
export type CustomRecord = {
  id: string;
  module_id: string;
  number: number;
  key: string;
  title: string;
  data: RecordData;
  owner_user_id: string | null;
  owner_name: string | null;
  branch_id: string | null;
  department_id: string | null;
  created_by: string | null;
  created_at: string;
  updated_at: string;
  version: number;
  can_edit: boolean;
  can_delete: boolean;
};
export type RefLabel = { kind: "user" | "customer" | "record"; label: string; sub?: string; module_key?: string };
export type RecordPage = Paged<CustomRecord> & { refs: Record<string, RefLabel>; can_create: boolean };
export type RelatedGroup = {
  module_key: string;
  module_name: string;
  field_key: string;
  field_label: string;
  total: number;
  items: { id: string; key: string; title: string }[];
};
export type RecordDetail = { record: CustomRecord; module: ModuleDetail; refs: Record<string, RefLabel>; related: RelatedGroup[] };
export type FormatTone = "green" | "amber" | "red" | "blue" | "gray";
export type FormatRule = Condition & { tone: FormatTone; whole_row: boolean };
export type ViewConfig = {
  columns: string[];
  filters: Condition[];
  sort: { field: string; dir: "asc" | "desc" } | null;
  formatting: FormatRule[];
};
export type SavedView = {
  id: string;
  module_id: string;
  name: string;
  owner_user_id: string;
  owner_name: string;
  is_shared: boolean;
  config: ViewConfig;
  position: number;
  updated_at: string;
  version: number;
  can_edit: boolean;
};
export type ViewList = { data: SavedView[]; can_share: boolean };

// ---------------------------------------------------------------------------
// Workflow automation (Phase 8a)
// ---------------------------------------------------------------------------
export type StepType = "create_task" | "set_fields" | "assign_owner" | "add_note" | "send_email" | "wait" | "check" | "request_approval";
export type WorkflowTrigger = { entity: EntityKey; event: string; field?: string };
export type WorkflowConditions = { mode: "all" | "any"; rules: Condition[] };
export type WorkflowStep = { id: string; type: StepType; config: Record<string, unknown> };
export type WorkflowDefinition = { trigger: WorkflowTrigger; conditions: WorkflowConditions; steps: WorkflowStep[] };
export type WorkflowCatalog = {
  entities: { entity: EntityKey; events: string[]; settable: string[] }[];
  step_types: StepType[];
};
export type Workflow = {
  id: string;
  name: string;
  description: string | null;
  definition: WorkflowDefinition;
  published_version: number | null;
  is_active: boolean;
  has_draft_changes: boolean;
  runs_total: number;
  runs_failed: number;
  last_run_at: string | null;
  runs_as: string | null;
  updated_at: string;
  version: number;
};
export type WorkflowList = { data: Workflow[]; can_manage: boolean; catalog: WorkflowCatalog };
export type WorkflowVersionInfo = { number: number; published_by: string | null; published_at: string };
export type WorkflowDetail = Workflow & {
  published: WorkflowDefinition | null;
  versions: WorkflowVersionInfo[];
  can_manage: boolean;
  catalog: WorkflowCatalog;
};
export type RunStatus = "queued" | "running" | "waiting" | "retrying" | "succeeded" | "failed" | "cancelled";
export type WorkflowRun = {
  id: string;
  workflow_id: string;
  workflow_name: string;
  version: number;
  event: string;
  record_type: EntityKey;
  record_id: string;
  record_label: string | null;
  status: RunStatus;
  next_step: number;
  step_count: number;
  attempts: number;
  next_attempt_at: string;
  last_error: string | null;
  created_at: string;
  started_at: string | null;
  finished_at: string | null;
};
export type WorkflowRunPage = { data: WorkflowRun[]; total: number; page: number; per_page: number };
export type StepLogStatus = "succeeded" | "failed" | "skipped" | "waiting";
export type StepLog = {
  id: string;
  step_index: number;
  step_type: StepType;
  attempt: number;
  status: StepLogStatus;
  message: string;
  output: Record<string, unknown>;
  duration_ms: number;
  created_at: string;
};
export type WorkflowRunDetail = WorkflowRun & { steps: WorkflowStep[]; logs: StepLog[]; payload: Record<string, unknown>; can_manage: boolean };
export type TestRunResult = { run_id: string; conditions_met: boolean };

// ---------------------------------------------------------------------------
// Approvals (Phase 8b)
// ---------------------------------------------------------------------------
export type ApprovalMode = "any" | "all" | "sequence";
export type ApprovalStatus = "pending" | "approved" | "rejected" | "expired" | "cancelled";
export type Approver = { position: number; user_id: string; name: string; decision: "approved" | "rejected" | null; comment: string | null; decided_at: string | null };
export type Approval = {
  id: string;
  title: string;
  details: string | null;
  workflow_id: string;
  workflow_name: string;
  run_id: string;
  record_type: EntityKey;
  record_id: string;
  record_label: string | null;
  mode: ApprovalMode;
  status: ApprovalStatus;
  expires_at: string | null;
  decided_at: string | null;
  created_at: string;
  version: number;
  approvers: Approver[];
  my_turn: boolean;
};
export type ApprovalPage = { data: Approval[]; total: number; page: number; per_page: number; waiting_for_me: number; can_view_all: boolean };

/* ---- Analytics & dashboards (Phase 9) ---- */

export type MeasureKind = "count" | "money" | "number" | "percent";
export type Viz = "kpi" | "line" | "column" | "bar" | "donut" | "funnel" | "table" | "forecast";
export type RangePreset =
  | "today"
  | "yesterday"
  | "last_7_days"
  | "last_30_days"
  | "last_90_days"
  | "this_week"
  | "this_month"
  | "last_month"
  | "this_quarter"
  | "last_quarter"
  | "this_year"
  | "last_year"
  | "last_12_months"
  | "next_30_days"
  | "all_time"
  | "custom";
export type AnalyticsFilter = { dim: string; op?: "is" | "is_not"; value: string | null };
export type Spec = {
  source: string;
  measure: string;
  date_field?: string | null;
  range: { preset: RangePreset; from?: string | null; to?: string | null };
  group_by?: string | null;
  filters: AnalyticsFilter[];
  limit?: number | null;
  compare: boolean;
};
export type SourceInfo = {
  key: string;
  record: string;
  measures: { key: string; kind: MeasureKind; additive: boolean }[];
  dims: { key: string; kind: "enum" | "ref" | "text"; values: string[]; person: boolean }[];
  dates: string[];
};
export type AnalyticsPoint = { key: string | null; label: string | null; value: string | null };
export type QueryResult = {
  kind: MeasureKind;
  currency: string | null;
  from: string | null;
  to: string | null;
  total: string | null;
  previous: string | null;
  previous_from: string | null;
  previous_to: string | null;
  group_by: string | null;
  points: AnalyticsPoint[];
  other: string | null;
  record: string;
};
export type DrillRow = { id: string; title: string | null; person: string | null; date: string | null; value: string | null };
export type DrillPage = { record: string; kind: MeasureKind; data: DrillRow[]; total: number; page: number; per_page: number };
export type ForecastPoint = { key: string; value: number; lower: number; upper: number };
export type Forecast = {
  kind: MeasureKind;
  currency: string | null;
  history: AnalyticsPoint[];
  forecast: ForecastPoint[];
  method: string;
  mape: number | null;
};
export type Dashboard = {
  id: string;
  name: string;
  description: string | null;
  owner_user_id: string;
  owner_name: string | null;
  is_shared: boolean;
  is_home: boolean;
  widget_count: number;
  updated_at: string;
  version: number;
  can_edit: boolean;
};
export type DashboardWidget = {
  id: string;
  title: string;
  viz: Viz;
  spec: Spec;
  position: number;
  width: 3 | 4 | 6 | 8 | 12;
  height: 1 | 2 | 3;
  version: number;
  available: boolean;
};
export type DashboardDetail = Dashboard & { widgets: DashboardWidget[] };
export type DashboardList = {
  data: Dashboard[];
  home_id: string | null;
  can_share: boolean;
  templates: { key: string; widgets: number }[];
};

// --- AI assistant -----------------------------------------------------------

export type AssistantConversation = { id: string; title: string; created_at: string; updated_at: string };

/** A chart an answer was built from: the query and the numbers at the time. */
export type AssistantArtifact =
  | { kind: "metric"; title: string | null; spec: Spec; result: QueryResult }
  | { kind: "forecast"; title: string | null; spec: Spec; result: Forecast };

export type AssistantMessage = {
  id: string;
  role: "user" | "assistant";
  content: string;
  artifacts: AssistantArtifact[];
  tools: { name: string; ok: boolean }[];
  outcome: "complete" | "refused" | "truncated" | "failed";
  created_at: string;
};

export type AssistantDetail = AssistantConversation & { messages: AssistantMessage[] };

export type AssistantAnswer = { conversation: AssistantConversation; question: AssistantMessage; answer: AssistantMessage };

export type DocumentRecordType = "lead" | "customer" | "opportunity" | "project" | "employee";

export type DocumentItem = {
  id: string;
  title: string;
  description: string | null;
  category: string | null;
  record_type: DocumentRecordType | null;
  record_id: string | null;
  owner_user_id: string;
  owner_name: string;
  expires_on: string | null;
  version: number;
  file_name: string | null;
  content_type: string | null;
  size_bytes: number | null;
  created_at: string;
  updated_at: string;
};

export type DocumentVersion = {
  version: number;
  file_name: string;
  content_type: string;
  size_bytes: number;
  sha256: string;
  note: string | null;
  uploaded_by_name: string;
  created_at: string;
};

export type DocumentDetail = DocumentItem & {
  record_label: string | null;
  versions: DocumentVersion[];
  can_edit: boolean;
  can_delete: boolean;
  previewable: boolean;
};

export type DocumentPage = { items: DocumentItem[]; total: number; can_upload: boolean };

export type NotificationKind = "task.assigned" | "approval.requested" | "leave.decided" | "document.expiring";

export type NotificationItem = {
  id: string;
  kind: NotificationKind | string;
  title: string;
  body: string | null;
  link: string | null;
  actor_name: string | null;
  read_at: string | null;
  created_at: string;
};

export type Inbox = { items: NotificationItem[]; unread: number; next: string | null };

export type NotificationPreference = { kind: NotificationKind; in_app: boolean; email: boolean; email_available: boolean };

/* ---- Integrations (Phase 11b) ---- */

export type ApiKey = {
  id: string;
  name: string;
  prefix: string;
  read_only: boolean;
  expires_at: string | null;
  last_used_at: string | null;
  revoked_at: string | null;
  created_at: string;
  user_id: string;
  user_name: string;
  status: "active" | "expired" | "revoked";
};
export type ApiKeyList = { items: ApiKey[]; can_create: boolean; can_manage: boolean };
export type CreatedApiKey = { key: ApiKey; token: string };

export type DeliveryStatus = "pending" | "sending" | "succeeded" | "failed";
export type Webhook = {
  id: string;
  name: string;
  url: string;
  events: string[];
  is_active: boolean;
  failure_streak: number;
  disabled_reason: string | null;
  created_at: string;
  updated_at: string;
  last_status: DeliveryStatus | null;
  last_delivery_at: string | null;
};
export type WebhookList = { items: Webhook[]; events: string[] };
export type CreatedWebhook = { webhook: Webhook; secret: string };
export type WebhookDelivery = {
  id: string;
  event: string;
  status: DeliveryStatus;
  attempts: number;
  next_attempt_at: string;
  last_status_code: number | null;
  last_error: string | null;
  duration_ms: number | null;
  created_at: string;
  finished_at: string | null;
  payload: Record<string, unknown>;
};
export type WebhookDetail = { webhook: Webhook; deliveries: WebhookDelivery[]; next: string | null };

export type MessageChannel = "sms" | "whatsapp";
export type MessagingProvider = {
  id: string;
  channel: MessageChannel;
  provider: "twilio" | "meta_whatsapp";
  label: string;
  settings: { account_sid?: string; from?: string; phone_number_id?: string };
  is_active: boolean;
  last_test_at: string | null;
  last_test_ok: boolean | null;
  last_error: string | null;
  updated_at: string;
};
export type OutboundMessage = {
  id: string;
  channel: MessageChannel;
  to_number: string;
  body: string;
  status: "queued" | "sending" | "sent" | "failed";
  error: string | null;
  sent_by: string | null;
  sent_by_name: string | null;
  created_at: string;
  sent_at: string | null;
};
export type MessageThread = {
  items: OutboundMessage[];
  channels: MessageChannel[];
  can_send: boolean;
  suggested_to: string | null;
};

export type ImportEntity = "lead" | "customer";
export type ImportField = {
  key: string;
  label: string;
  required: boolean;
  aliases: string[];
  field_type: string | null;
};
export type ParsedImportFile = { file_name: string; headers: string[]; rows: string[][] };
export type ImportProblem = { row: number; field: string | null; message: string };
export type ImportResult = {
  id: string | null;
  dry_run: boolean;
  total: number;
  created: number;
  skipped: number;
  rejected: number;
  problems: ImportProblem[];
};
export type ImportRecord = {
  id: string;
  entity: ImportEntity;
  file_name: string | null;
  total: number;
  created: number;
  skipped: number;
  rejected: number;
  problems: ImportProblem[];
  created_by_name: string;
  created_at: string;
};
