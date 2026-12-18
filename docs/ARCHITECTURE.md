# System Architecture

> Status: **Phase 1 — Foundation** (this document is the source of truth; update it with every phase).

## 1. Requirements analysis (condensed)

The platform is a *business operating system* for groups of companies. The requirements collapse into six hard architectural drivers:

| Driver | Consequence for the architecture |
|---|---|
| Many independent companies on one platform, users that belong to several of them with different roles | Multi-tenancy is the **first-class concept**. Every tenant-owned row carries `company_id`; isolation is enforced in the application *and* in PostgreSQL (Row-Level Security). |
| Fine-grained, configurable permissions (platform → company → branch → department → module → record) | A data-driven RBAC + ABAC engine whose roles/grants live in the database, evaluated on the backend for every request. The frontend only *mirrors* permissions for UX. |
| No-code customisation (custom fields, forms, modules, views, workflows) | Metadata-driven records: typed core tables for built-in entities, plus a JSONB `custom` column validated against field definitions, and a generic `custom_records` store for admin-defined modules. |
| Automation, AI, analytics, document processing | CPU/ML/LLM-heavy work lives in a **separate Python service**, called through an authenticated internal API and a Redis job queue. Rust stays the single authority over data and permissions. |
| Auditability and security | Append-only `audit_logs`, all writes go through one transaction helper that sets tenant context and records audit events. |
| Start small, scale to enterprise | **Modular monolith** in Rust (one deployable, strict module boundaries), stateless HTTP layer, PostgreSQL + Redis. Modules can be split out later along the same boundaries. |

## 2. High-level topology

```
                ┌──────────────────────────────────────────────┐
  Browser/PWA → │  web  (Next.js, React, TS)                   │
                │  - SSR shell, design system, offline cache    │
                └───────────────┬──────────────────────────────┘
                                │ HTTPS  /api/v1/*  + WebSocket /ws
                ┌───────────────▼──────────────────────────────┐
                │  api  (Rust · Axum · Tokio · SQLx)           │
                │  modular monolith — the ONLY writer of        │
                │  business data, the ONLY permission authority │
                │  ┌────────┬────────┬────────┬──────────────┐ │
                │  │identity│tenancy │ authz  │ crm / hr /…  │ │
                │  └────────┴────────┴────────┴──────────────┘ │
                └──┬─────────────┬───────────────┬─────────────┘
                   │SQL (RLS)    │jobs/pubsub    │internal HTTP (HMAC-signed)
           ┌───────▼─────┐ ┌─────▼─────┐  ┌──────▼────────────────────┐
           │ PostgreSQL  │ │  Redis    │  │ intelligence (Python,      │
           │ (primary)   │ │ cache,    │◄─┤ FastAPI) AI assistant,     │
           └─────────────┘ │ queues    │  │ forecasting, reports, docs │
                           └───────────┘  └──────┬────────────────────┘
                                                 │ reads data ONLY through
                                                 │ api's internal endpoints,
                                                 │ on behalf of a user token
                           ┌───────────────┐     │
                           │ S3-compatible │◄────┘ (document blobs)
                           │ object storage│
                           └───────────────┘
```

### Service boundaries

| Service | Owns | Must never |
|---|---|---|
| **api** (Rust) | Identity, sessions, tenancy, permissions, all business entities, workflow execution engine, notifications, audit log, file-upload authorisation (pre-signed URLs), WebSocket fan-out. | Call an LLM directly, run heavy analytics. |
| **intelligence** (Python) | AI assistant (NL → *tool calls* against the api), forecasting/scoring models, report rendering, document OCR/parsing, CSV/Excel import parsing, integration adapters that need Python SDKs. | Hold its own copy of business data or connect to PostgreSQL with write access. Every data read goes through the api **with the end user's delegated, permission-checked context**, so AI can never see more than the user can. |
| **web** (Next.js) | Presentation, client-side caching, offline drafts, i18n rendering. | Make authorisation decisions that are not re-checked by the api. |

### Communication

* **web → api**: REST JSON over HTTPS (`/api/v1`), WebSocket `/ws` for live updates. Auth: short-lived access JWT (15 min) in memory + rotating refresh token in an `HttpOnly; Secure; SameSite=Strict` cookie.
* **api → intelligence**: synchronous internal HTTP for interactive requests (AI chat), Redis streams for jobs (reports, imports, scoring). Every request carries an `X-Internal-Signature` HMAC-SHA256 over `timestamp + method + path + body` with a shared secret, and a 5-minute replay window.
* **intelligence → api**: only via `/internal/v1/*` endpoints, presenting a *delegation token* minted by the api for one user + one company + bounded scopes + short TTL. The api evaluates permissions exactly as for that user.

## 3. Multi-tenant data isolation

Model: **shared database, shared schema, tenant column + PostgreSQL Row-Level Security**.

1. Every tenant-owned table has `company_id uuid NOT NULL REFERENCES companies(id)` and a composite index starting with `company_id`.
2. `ALTER TABLE … ENABLE ROW LEVEL SECURITY; ALTER TABLE … FORCE ROW LEVEL SECURITY;` with policy
   `USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company())`.
3. The api connects as role **`crm_app`** (no ownership, `NOBYPASSRLS`). Migrations run as **`crm_owner`**.
4. Every request that touches tenant data opens a transaction through `db::TenantTx::begin(pool, &ctx)`, which executes
   `SELECT set_config('app.company_id', $1, true), set_config('app.user_id', $2, true)` (transaction-local — safe with connection pooling).
5. If no company is set, `app_current_company()` returns `NULL` and **every policy evaluates to false** → fail-closed.
6. Cross-company views (owner dashboard) are implemented by iterating the companies the user is a member of, each in its own tenant transaction — never by disabling RLS.
7. Application code still filters by `company_id` explicitly (defence in depth); RLS is the safety net that catches a forgotten `WHERE`.

Platform-level tables (`users`, `companies`, `company_memberships`) have their own policies keyed on `app.user_id` (a user sees companies they are a member of).

The integration test-suite (`backend/tests/tenant_isolation.rs`) proves: rows of company A are invisible and un-writable from a transaction scoped to company B, and nothing is visible with no tenant context.

## 4. Permission model (RBAC + ABAC)

```
permission key   = <module>.<resource>.<action>       e.g. crm.leads.edit
action           ∈ view create edit delete approve export assign share manage configure
grant            = (role_id, permission_key, scope)
scope            ∈ own < team < department < branch < company      (record-level breadth)
role             = company-defined (cloned from system templates: Owner, Admin, Manager, Employee, Read-only)
role assignment  = (membership_id, role_id, branch_id?, department_id?)   ← where the role applies
record share     = (resource, record_id, principal, actions)          ← explicit per-record exceptions
platform admin   = users.is_platform_admin (platform operations only, NO implicit tenant data access)
```

**Evaluation** (`backend/src/authz`):

1. Resolve the `Principal` for (user, active company): membership must be `active`, else 403.
2. Collect grants from all roles assigned to that membership, filtered to the requested permission key.
3. A role assignment with `branch_id`/`department_id` restricts the grant to records in that branch/department.
4. The broadest applicable scope wins; the check returns an `AccessDecision` (`Denied` or `Allowed { scope, branch_ids, department_ids }`).
5. Repositories translate that decision into SQL predicates (`owner_id = $user`, `branch_id = ANY($branches)`, …) so list endpoints only return authorised rows — no post-filtering.
6. Field-level restrictions (e.g. salary) use dedicated permission keys (`hr.employees.salary.view`) and are applied by the serializer.

The **catalog** of permission keys is defined in code (`authz::catalog`) and synced to the `permissions` table by migration/seed so the role editor in the UI can render it. Unknown keys are rejected at compile time (typed constants).

## 5. API conventions

| Topic | Convention |
|---|---|
| Base path | `/api/v1/…` (public), `/internal/v1/…` (service-to-service), `/health/*`, `/api/openapi.json` |
| Tenant selection | `X-Company-Id: <uuid>` header on every tenant-scoped request. Validated against active membership; never trusted alone. |
| Naming | Plural nouns, kebab-case paths (`/sales-orders`), snake_case JSON fields. |
| IDs | UUID v7 (time-ordered, index-friendly, non-enumerable). |
| Timestamps | RFC 3339 UTC (`created_at`, `updated_at`). Display TZ is a user/company preference. |
| Money | `{ "amount": "1250.00", "currency": "INR" }` — decimal string, never float. DB type `numeric(18,4)`. |
| Pagination | Cursor based: `?limit=50&cursor=<opaque>` → `{ "data": [...], "page": { "next_cursor": "…", "has_more": true } }`. |
| Filtering/sorting | `?filter[status]=open&sort=-created_at` |
| Concurrency | Every mutable entity has `version int`. Updates require `If-Match: <version>` → `409 conflict` on mismatch. |
| Idempotency | `Idempotency-Key` header on POST that create records/payments; stored 24 h. |
| Errors | `{"error":{"code":"forbidden","message":"…","details":{…},"request_id":"…"}}` with stable machine codes: `bad_request, validation_failed, unauthenticated, forbidden, not_found, conflict, rate_limited, internal`. |
| Request tracing | `X-Request-Id` accepted or generated, echoed in response and logs. |
| Docs | OpenAPI 3.1 generated from code (`utoipa`), served at `/api/openapi.json`. |

## 6. Repository layout

```
.
├── backend/                 Rust modular monolith (crate: crm-api)
│   ├── migrations/          SQLx migrations (run as crm_owner)
│   ├── src/
│   │   ├── main.rs          binary entrypoint
│   │   ├── lib.rs           router assembly (used by tests)
│   │   ├── config.rs        typed env configuration
│   │   ├── error.rs         AppError → error envelope
│   │   ├── db.rs            pools, TenantTx (RLS context)
│   │   ├── telemetry.rs     structured logging
│   │   ├── authz/           permission catalog + evaluator
│   │   ├── audit.rs         audit-log writer
│   │   ├── internal_auth.rs HMAC signing for calls to Python
│   │   └── http/            routes, middleware, OpenAPI
│   └── tests/               integration tests (real PostgreSQL)
├── services/intelligence/   Python FastAPI service
├── frontend/                Next.js app + design system
├── infra/                   docker-compose, postgres bootstrap
├── docs/                    architecture, database, design system, roadmap
└── .github/workflows/       CI
```

Each future business module (crm, hr, projects, automation, …) is added as `backend/src/modules/<name>/{mod.rs, routes.rs, repo.rs, model.rs}` and only talks to other modules through their public Rust API, never their tables.

## 7. Cross-cutting concerns

* **Logging**: `tracing` JSON logs with `request_id`, `user_id`, `company_id`, latency. No PII or secrets in logs.
* **Configuration**: 12-factor env vars, validated at startup; the process refuses to boot with weak secrets in `production`.
* **Passwords**: Argon2id (Phase 2). **MFA**: TOTP + recovery codes (Phase 2).
* **Rate limiting**: token bucket per IP and per user in Redis (Phase 2/12).
* **Uploads**: files go through the API, which checks permission and size, detects the type from the content (allow-list) and stores the file privately under the company's prefix in S3-compatible storage. Downloads are served only by the API with a sandboxing CSP.
* **Sensitive fields** (salary, bank details, API keys): encrypted at the application layer (AES-256-GCM, key from KMS/env, key-id stored with the ciphertext).
* **Real time**: WebSocket per user; server publishes events on Redis pub/sub channel `company:<id>` filtered by permission before delivery.
* **Offline/PWA** (Phase 12b): opt-in per person and device.
  * A service worker (`public/sw.js`) keeps the app's pages, network-first and cached per build, and its static assets, cache-first. It never touches `/api/`.
  * The app keeps API data in IndexedDB (`crm-offline`), keyed by user and company: up to 1 500 recently read GET responses.
  * Writes made offline wait in an ordered outbox with an idempotency key each, so a retry never applies twice.
  * Sync (`lib/offline/engine.ts`) replays the outbox in order when the connection returns. On a `409` version conflict it fetches the current record and runs a three-way merge of base, mine and theirs:
    * fields only one side changed are merged and resent automatically;
    * fields both sides changed wait for the person to choose.
  * Later changes to a held record wait behind it.
  * Signing out wipes that user's stores; turning offline use off drops the cached records.
