/**
 * Typed client for the core API. Every non-2xx response is converted into an
 * `ApiError` carrying the server's stable error `code` and `request_id`.
 */

export const API_URL = process.env.NEXT_PUBLIC_API_URL ?? "http://localhost:8080";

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
};

export async function apiRequest<T>(path: string, opts: RequestOptions = {}): Promise<T> {
  const headers: Record<string, string> = { Accept: "application/json" };
  if (opts.body !== undefined) headers["Content-Type"] = "application/json";
  if (opts.companyId) headers["X-Company-Id"] = opts.companyId;
  if (opts.accessToken) headers["Authorization"] = `Bearer ${opts.accessToken}`;
  if (opts.csrf) headers["X-CSRF-Protection"] = "1";
  const doFetch = opts.fetchImpl ?? fetch;
  let res: Response;
  try {
    res = await doFetch(`${API_URL}${path}`, {
      method: opts.method ?? "GET",
      headers,
      body: opts.body === undefined ? undefined : JSON.stringify(opts.body),
      credentials: "include",
      signal: opts.signal,
    });
  } catch (err) {
    if (err instanceof DOMException && err.name === "AbortError") throw err;
    throw new ApiError(0, "network", "Cannot reach the server");
  }
  if (!res.ok) throw await parseError(res);
  if (res.status === 204 || res.status === 202) return undefined as T;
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
