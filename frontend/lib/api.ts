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
  signal?: AbortSignal;
  fetchImpl?: typeof fetch;
};

export async function apiRequest<T>(path: string, opts: RequestOptions = {}): Promise<T> {
  const headers: Record<string, string> = { Accept: "application/json" };
  if (opts.body !== undefined) headers["Content-Type"] = "application/json";
  if (opts.companyId) headers["X-Company-Id"] = opts.companyId;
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
