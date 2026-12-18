# Database Design

PostgreSQL 16 is the system of record. Migrations live in `backend/migrations/` and are applied with `crm-api migrate` (owner role). Every phase adds its own migration; migrations are never edited after they ship.

## Roles

| Role | Used by | Notes |
|---|---|---|
| `crm_owner` | migrations only | Owns all tables, therefore bypasses RLS. Never given to the API. The API refuses to start in production with this role in `DATABASE_URL`. |
| `crm_app` | API runtime | `NOBYPASSRLS`; only the grants it needs. `audit_logs` is `SELECT, INSERT` only (append-only). Cannot `INSERT` users/companies directly — those go through `SECURITY DEFINER` provisioning functions (Phases 2–3). |

## Conventions

* Primary keys: `uuid`, generated as UUID v7 in the application (DB default `gen_random_uuid()` as a fallback).
* Every tenant-owned table: `company_id uuid NOT NULL`, RLS policy `tenant_isolation`, and `UNIQUE (company_id, id)` so children can use **composite foreign keys** `(company_id, x_id) → parent(company_id, id)`. This makes it impossible, at the constraint level, for a row to reference a parent in a different company.
* Mutable entities: `created_at`, `updated_at`, `version` (bumped by the `app_touch_row` trigger; used for optimistic concurrency via `If-Match`).
* Soft deletion: `deleted_at timestamptz` on business entities; unique indexes are partial (`WHERE deleted_at IS NULL`). Join/link tables are hard-deleted.
* Money: `numeric(18,4)` + `char(3)` currency. Never floats.
* Flexible data: `jsonb` only for genuinely schemaless data (addresses, settings, custom-field values validated by the app).
* Index every foreign key used for lookups, leading with `company_id`.

## Implemented (Phase 1)

```
users ─┐                       permissions (global catalog)
       │                              │
       ▼                              ▼
company_memberships ──► membership_roles ──► roles ──► role_permissions
   │   (user × company,        (role + optional branch/department restriction)
   │    reports_to → self: unlimited hierarchy)
   ▼
companies ◄── branches ◄── departments (parent → self: unlimited hierarchy)

audit_logs (append-only, per company or platform-level)
```

| Table | Purpose |
|---|---|
| `users` | One identity across all companies. Lower-cased unique email, locale (`en/gu/hi`), timezone, platform-admin flag (platform ops only — no implicit tenant data access). |
| `companies` | Tenants: legal identity, GSTIN/tax id, branding (logo, brand colour), currency, timezone, locale, settings. |
| `branches` | Offices per company; one headquarters per company (partial unique index). |
| `departments` | Optional branch, unlimited nesting via `parent_id`. |
| `company_memberships` | A user's employment in one company: status, employee code, title, home branch/department, `reports_to_id` (org chart). |
| `permissions` | Catalog of permission keys (mirrors `authz/catalog.rs`, enforced by test). |
| `roles`, `role_permissions` | Company-defined roles; each grant carries a scope `own/team/department/branch/company`. |
| `membership_roles` | Assign a role to a membership, optionally restricted to a branch and/or department. |
| `audit_logs` | Who did what, when, from where (`request_id`, IP, UA), with a JSON diff. |

## Implemented (Phase 2 — authentication)

All auth tables are **per-user** (no `company_id`) and protected by an `own_rows` RLS policy: `user_id = app_current_user()`. The few flows that must find a user *before* anyone is signed in go through narrow `SECURITY DEFINER` functions (`search_path` pinned, `EXECUTE` revoked from `PUBLIC`, granted to `crm_app` only), so the runtime role never gets a table-wide read.

| Object | Purpose |
|---|---|
| `users` (+columns) | `failed_login_count`, `locked_until` (lockout), `password_changed_at`, `mfa_enabled`. |
| `sessions` | One per signed-in device: user agent, IP, created/last-seen/expiry, `revoked_at` + reason. Access tokens carry the session id and are rejected once it is revoked. |
| `refresh_tokens` | Rotating opaque tokens (SHA-256 stored). A used token presented again revokes the whole session (reuse detection). |
| `login_events` | Sign-in history: success / failure kind, IP, user agent. |
| `mfa_totp` | TOTP secret encrypted with AES-256-GCM (`key_id` for rotation), `confirmed_at`, `last_used_step` (replay guard). |
| `mfa_recovery_codes` | Ten single-use codes, SHA-256 stored. |
| `password_reset_tokens` | Single-use, 60-minute, SHA-256 stored; consuming one revokes all sessions. |
| `auth_lookup_user()`, `auth_register_user()`, `auth_find_refresh_token()`, `auth_find_reset_token()` | The pre-authentication lookups described above. |

## Implemented (Phase 3 — companies & organisation)

| Object | Purpose |
|---|---|
| `role_templates`, `role_template_permissions` | Global (non-tenant) blueprints for the system roles *Admin*, *Manager* and *Employee*, copied into every new company. |
| `company_invitations` | Tenant table (RLS): email, optional role / branch / department, SHA-256 token hash, 7-day expiry, status `pending/accepted/revoked`; one pending invite per email per company. |
| `app_scope_permits(filter, owner, branch, department)` | Immutable SQL predicate used by list endpoints so row-level scope (own/team/department/branch/company, plus branch/department-limited assignments) is enforced **in SQL**, not after fetching. |
| `provision_company()` | `SECURITY DEFINER`: creates the company, its head-office branch, the caller's owner membership and the system roles in one transaction. |
| `invitation_preview()`, `accept_invitation()` | `SECURITY DEFINER`: look up an invitation by token hash before the invitee belongs to the company; acceptance checks expiry and email, creates or reactivates the membership, assigns the role and writes an audit row. |
| `owner_overview()` | `SECURITY DEFINER`: per-company counts for every company the caller owns (portfolio dashboard). |

## Implemented (Phase 4 — HR)

| Object | Purpose |
|---|---|
| `shifts` | Start/end time, grace minutes, `weekly_off smallint[]` (0 = Sunday); exactly one default per company. |
| `employee_profiles` | 1:1 with a membership: gender, phone, personal email, address (jsonb), emergency contacts (jsonb, ≤5), employment type, probation end, shift; versioned. |
| `employee_compensation` | Append-only salary history. Amount + currency + frequency sealed with AES-256-GCM (`ciphertext`, `key_id`); only `effective_from` is visible in plain text or audit rows. |
| `holidays` | Company-wide or branch-specific; optional holidays do not reduce leave days. Unique per date and branch. |
| `attendance_records` | One per membership per work date; check-in/out timestamps, `is_late`, source `self`/`manual`, correction note and editor. |
| `leave_types` | Code, name, colour, yearly allowance (`NULL` = unlimited), paid flag, active flag. |
| `leave_requests` | Dates, half-day flag, computed `days`, status `pending/approved/rejected/cancelled`, decision by/at/note. |
| `app_local_now(tz)` | Current timestamp in the company time zone (falls back to UTC). |
| `app_seed_hr_defaults()` | Seeds the default shift and Casual/Sick/Unpaid leave types in the company's language at provisioning. |

## Implemented (Phase 5 — CRM)

| Object | Purpose |
|---|---|
| `lead_sources` | Where leads come from; unique by lower-case name; deactivate to retire, delete only when unused. Seeded in the company's language. |
| `leads` | Person + optional company, email/phone (generated `phone_key` = last 10 digits), source, estimated value + currency, tags (≤20), address (jsonb), status `new/contacted/qualified/unqualified/lost/converted`, lost reason, score 0–100, owner with branch/department following the owner's membership, `converted_customer_id` (required iff converted), soft delete. |
| `customers` | Individual or business: names, email/phone, website, tax id, industry, tags, source, owner placement, status `active/inactive`, originating `lead_id`, `last_activity_at`, soft delete. |
| `customer_contacts` | People at a customer; at most one primary (partial unique index), max 100. |
| `customer_addresses` | Labelled billing/shipping/office/home/other; at most one default, max 20. |
| `crm_activities` | Timeline for exactly one lead or customer: `note/call/meeting/email` written by people, `system` entries with an `event` + jsonb `data`, permanent. |
| `crm_segments` | Saved customer filters (`criteria` jsonb: kind, status, tags any/all, source, owner, city, created after, inactive days) with a colour. |
| `app_touch_crm_row()` | Version trigger that ignores score / last-activity / generated-column changes so background updates never cause edit conflicts. |
| `app_phone_key(text)` | Digits-only last-10 key used for duplicate detection. |
| `app_seed_crm_defaults(company, names)` | Seeds default lead sources at provisioning. |

## Implemented (Phase 6a — sales)

| Object | Purpose |
|---|---|
| `pipelines` | Named sales pipelines; exactly one default per company (partial unique index), unique lower-case name, the default must be active. Seeded in the company's language. |
| `pipeline_stages` | Ordered stages of kind `open/won/lost`; won is fixed at 100 % and lost at 0 %; a pipeline keeps at least one of each kind; stages holding deals cannot be deleted. |
| `opportunities` | Deal with title, customer and/or lead, stage (composite FK keeps it in the company), status mirroring the stage kind, amount `numeric(14,2)`, probability, board `position`, expected close, closed at / lost reason, owner placement, soft delete. |
| `crm_activities.opportunity_id` | Timeline entries may now belong to an opportunity; `crm_activities_one_parent` requires exactly one of lead / customer / opportunity. |
| `document_sequences`, `app_next_document_number(kind, prefix, year)` | Gap-free per company, kind and year numbering (`Q-2026-0001`, `SO-2026-0001`) under a row lock. |
| `quotations` + `quotation_lines` | Customer document with issue / valid-until dates, currency, status `draft/sent/accepted/declined`, notes and terms; lines hold quantity, unit price, discount %, tax % and the computed gross / net / tax, with stored subtotal, discount, tax and total. |
| `sales_orders` + `sales_order_lines` | Confirmed orders (from an accepted quotation — at most one order per quotation — or created directly), status `confirmed/fulfilled/cancelled` with a required cancel reason. |
| `sales_targets` | Per person and period (unique), target amount, commission rate 0–100 %; achievement is computed live from non-cancelled orders. |
| `app_seed_sales_defaults(company, name, stages)` | Seeds the default pipeline at provisioning (existing companies were backfilled). |

## Implemented (Phase 6b — projects, tasks and time)

| Object | Purpose |
|---|---|
| `projects` | Code (`^[A-Z][A-Z0-9]{1,9}$`, unique among live projects) used to number tasks (`CLN-12`), name, optional customer, status `planned/active/on_hold/completed/cancelled`, dates, colour, owner placement, `next_task_number` (ignored by the version trigger), soft delete (also soft-deletes its tasks). |
| `project_members` | Who works on a project. Members see the project and every task in it even when their role scope would not; the owner cannot be removed. |
| `milestones` | Named dates in a project with an optional completion time; tasks may point at one through a composite FK that keeps both in the same project. |
| `tasks` | Personal (no project) or numbered within a project; status `todo/in_progress/review/done` with `completed_at` set exactly when done; priority; start / due dates; estimate; board `position`; assignee placement; `recurrence` (`daily/weekly/monthly`, interval, until) — finishing a repeating task creates the next one with a fresh copy of its checklist. |
| `task_dependencies` | Finish-to-start links within one project (or between personal tasks); cycles are refused with a recursive check and a task cannot be marked done while something it waits for is open. |
| `task_checklist_items`, `task_comments` | Ordered steps (max 100 per task) and discussion; comments are deleted by their author or someone who may delete the task. |
| `time_entries` | Timer sessions and hand-logged entries (1–1440 minutes, never in the future). A running entry has no end and no minutes; a partial unique index allows one running timer per person and company. Starting a timer stops the running one and moves a to-do task to in progress. |

Visibility: a task is visible when the role's `work.tasks.view` scope covers its assignee placement, or the caller created it, or is a member of its project. Everyone's time requires `work.time.view`; without it a timesheet lists the caller's own entries only.

## Implemented (Phase 7a — no-code modules)

| Object | Purpose |
|---|---|
| `custom_modules` | Admin-defined module: key (`^[a-z][a-z0-9_]{1,39}$`, unique among live modules), singular/plural names, icon, colour, record number prefix (unique) and `next_number` (ignored by the version trigger), title field, form `layout` (jsonb sections `{title, columns 1|2, fields[]}`, validated by the app), on/off, soft delete (also soft-deletes its records). |
| `custom_fields` | Typed field of a module: key (unique within the module), label, one of 16 types (text, long text, number, money, percent, date, date & time, yes/no, choice, choices, email, phone, web link, person, link to a customer or module record, formula), required, unique (not for yes/no, choices, formula, long text), help text, `options` jsonb (choices, decimals, currency, min/max, length, formula, link target, `visible_if` condition), position, archive time. |
| `custom_records` | Numbered record (`HB-0007`) with `data` jsonb keyed by field key (GIN-indexed), a derived `title`, owner placement, creator / last editor, soft delete. Every write is checked field by field; formulas and hidden conditional values are computed on the server; unique values are serialised with an advisory lock. |
| `custom_views` | Saved list views: columns, filters, sort and conditional formatting (jsonb, validated against the module's fields), private to the owner or shared with the company (`custom.views.share`). |

Visibility: records follow `custom.records.view` scope on the owner placement, plus the records a person created. Formulas are a small safe expression language (`+ − × ÷`, `round`, `min`, `max`, `abs`, `days(from, to)`) parsed identically in Rust and TypeScript; references must be number or date fields and cycles are refused.

## Implemented (Phase 7b — custom fields on built-in records)

| Object | Purpose |
|---|---|
| `custom_modules.entity` | `lead`, `customer`, `opportunity` or `task` on the hidden module that holds that record type's custom fields and form layout (key = entity name; those keys are reserved for user modules; created when a builder first opens it). Number prefixes are unique among user modules only. |
| `leads.custom_data`, `customers.custom_data`, `opportunities.custom_data`, `tasks.custom_data` | jsonb object of custom values by field key, checked by the same engine as module records (types, formulas, visibility, required, links, unique values) when a create or an update carries `custom`; edits that leave `custom` out never re-check it. Recurring tasks copy them to the next occurrence. |

Lists (`/leads`, `/customers`, `/tasks`, `/opportunities` and the board) accept `custom` — a JSON list of conditions on custom fields. Single-record responses carry `custom_refs`, labels of the people, customers and records the values link to.

## Implemented (Phase 8a — workflow automation)

| Object | Purpose |
|---|---|
| `workflows` | Name, description, the draft `definition` (`{trigger, conditions, steps}`, validated by the API), the published version number, the trigger entity/event copied from it for fast matching, `is_active` (only when published). Runs use the access of the person who last changed the workflow (`updated_by`, else `created_by`). Soft-deleted. |
| `workflow_versions` | Immutable published definitions numbered per workflow. Runs pin the version they started on. |
| `workflow_runs` | One execution: event, record type and id, a snapshot of the record when queued, `status` (queued → running → succeeded/failed; waiting and retrying park it until `next_attempt_at`; cancelled), `next_step`, `attempts`, `locked_until` lease, `last_error`. Inserted by record handlers inside the transaction that changes the record. |
| `workflow_step_logs` | Append-only (`crm_app` may only SELECT and INSERT): step index and type, attempt, status (succeeded, failed, skipped, waiting), message, output, duration. |
| `app_claim_workflow_runs(limit, lease)` | SECURITY DEFINER: the only cross-tenant read. Claims due runs with `FOR UPDATE SKIP LOCKED`, leases them, reclaims runs whose worker died, and returns id, company and run-as user. Every step then runs in a normal tenant-scoped transaction under RLS with that user's permissions-loaded context. |

Permissions: `automation.workflows.view` (admins, managers) and `automation.workflows.manage` (admins).

## Implemented (Phase 8b — approvals)

Approvals are a workflow step (`request_approval`) rather than separate definitions: the step's settings (approvers, mode, expiry, title, details) live in the published workflow version, so they are versioned with it.

| Object | Purpose |
|---|---|
| `approval_requests` | One per run and step (`UNIQUE(run_id, step_index)`, so a retried step never asks twice): the record it is about (type, id, label at the time), rendered title and details, `mode` (any — first approval wins; all — everyone must approve; sequence — one after another), `status` (pending → approved/rejected/expired/cancelled), `expires_at`, `decided_at`, `version` for optimistic concurrency. The run waits in `waiting` until the request settles. |
| `approval_steps` | One row per approver in order (`position`): the approver (owner, their manager via `reports_to`, or named people; only active members, duplicates removed), `decision`, `comment`, `decided_at`. Only the approver whose turn it is can decide; anyone else gets 409, and people who are neither approvers nor allowed to view automation get 404. |
| trigger `workflow_runs_withdraw_approvals` | When a run is cancelled (directly, by pausing or deleting its workflow), its pending requests become `cancelled` in the same transaction. |

Approval moves the run on to the next step; rejection or expiry ends the run as succeeded with a skipped step log saying who rejected (with the comment) or that it expired. Approvers are emailed when it is their turn. The inbox (`/approvals?box=mine|decided|all`) needs no permission for one's own requests; `all` needs `automation.workflows.view`.

## Implemented (Phase 9 — analytics & dashboards)

Reports never take SQL from clients. `src/analytics/catalog.rs` is a fixed catalog of sources (leads, customers, opportunities, quotations, sales orders, tasks, leave), each with its permission, scope columns, measures, dimensions and date fields; a request only names keys from it, and every value is a bound parameter. Every query runs in the caller's tenant transaction under RLS **and** the caller's permission scope (`app_scope_permits`), so the same widget shows each viewer only what they may see. Money measures count only rows in the company currency, and the response says which currency that is.

| Object | Purpose |
|---|---|
| `dashboards` | Name, description, `owner_user_id`, `is_shared`, `version`, soft delete. Private dashboards are visible to their owner only; shared ones to everyone with `analytics.dashboards.view`, editable by the owner and holders of `analytics.dashboards.share`. Sharing shares the layout, never the numbers. |
| `dashboard_widgets` | `title`, `viz` (kpi, line, column, bar, donut, funnel, table, forecast), the query `spec` (jsonb, validated against the catalog and the viz on every write), `position`, `width` (3/4/6/8/12 of 12 columns), `height` (1–3), `version`. At most 40 per dashboard. |
| `dashboard_homes` | `(company_id, user_id)` → the dashboard a person opens first. Removed for others when a dashboard is unshared or deleted. |

Drill-down returns the records behind any number (paged, with `count(*) OVER()`); exports are CSV (UTF-8 BOM, formula-safe cells, ≤ 10 000 rows) and are audited as `analytics.exported`. Forecasts send complete monthly history to the intelligence service over the signed internal channel (Holt's damped trend with a fitted grid; 95 % range and back-tested error).

Permissions: `analytics.dashboards.view` (admins, managers, employees) and `analytics.dashboards.share` (admins, managers). Each source additionally needs its own view permission (for example leave needs `hr.leave.view`).

## Implemented (Phase 10 — AI assistant)

| Object | Purpose |
|---|---|
| `assistant_conversations` | `user_id`, `title` (1–120), timestamps, soft delete. RLS policy `own_conversations`: the company **and** `user_id = app_current_user()`, so not even owners or admins can read another person's questions. |
| `assistant_messages` | `role` (user, assistant), `content` (≤ 40 000), `artifacts` (charts: the validated analytics spec and its result at answer time), `tools` (name and ok/refused per lookup), `outcome` (complete, refused, truncated, failed), token counts. Policy `own_messages` follows the conversation's owner. Deleting a conversation removes its messages. |

The assistant never reads tables itself. Each tool call from the intelligence service comes back to `/internal/v1/delegated/{path}` with an HMAC-signed request (timestamp within 5 minutes, path and query included) and a delegation JWT (`kind: delegation`, user, session, company, 5-minute TTL). The core checks the signature, the token and that the session is still active, accepts only listed read paths, forces `X-Company-Id` from the token and replays the request through the public router, so the person's permissions, scopes and RLS apply exactly as in their browser. The audit log records `assistant.asked` with the outcome and tool names only.

Migration `…015_membership_visibility` replaces the `memberships` policy: with a company set, only that company's memberships are visible (before, a person's own memberships in other companies were too, which let a lead be placed in another company's branch and confused owner and manager checks). Explicit `company_id = app_current_company()` filters were added to the same checks.

Permission: `ai.assistant.view` (admins, managers, employees).

## Implemented (Phase 11a — documents & notifications)

| Object | Purpose |
|---|---|
| `documents` | Title (1–200), description, category (1–60), optional link `record_type` (lead, customer, opportunity, project, employee) + `record_id` (both or neither — neither means the company library), owner placement (user, branch, department), `expires_on`, `reminded_stage` (30, 7, 0), `current_version`, soft delete. |
| `document_versions` | One row per upload: `version` (unique per document), `file_name`, sniffed `content_type`, `size_bytes`, `sha256`, `storage_key` (`{company}/{document}/{uuid}`), note, uploader. |
| `storage_trash` | Object keys waiting for deletion; the runtime role may only insert. `app_claim_storage_trash(limit)` (SECURITY DEFINER) hands them to the worker. |
| `notifications` | Recipient `user_id`, `kind` (`task.assigned`, `approval.requested`, `leave.decided`, `document.expiring`), title, body, relative `link`, actor, `read_at`, `email_status` (none, pending, sent, failed). Policies are own-only for select/update/delete; the runtime role can update only `read_at` and cannot insert. |
| `notification_preferences` | Per person and kind: `in_app`, `email`. Own-only. |

`app_notify(user, kind, title, body, link, email_default)` is the only way to create a notification: it checks the recipient is an active member of the current company and applies their preferences (in-app off → the row is stored already read, as an email-only record). `app_claim_notification_emails` / `app_mark_notification_email_failed` drive the email outbox; `app_queue_document_reminders()` notifies the uploader (and, for employee files, the employee) at 30, 7 and 0 days before expiry in the company's time zone; `app_prune_notifications()` removes read notifications after 180 days. The worker runs inside `serve` (or `crm-api worker`).

A document is visible only when its linked record is (a lead document follows lead visibility, an employee document needs that employee's HR view or being that employee); library documents use `documents.files.*` scopes. Downloads of employee documents are audited as `document.downloaded`.

Permissions: `documents.files.view|create|edit|delete` — admins all, managers view/create company-wide, edit branch, delete own; employees view company, create/edit/delete own.

## Implemented (Phase 11b — integrations)

| Object | Purpose |
|---|---|
| `api_keys` | Personal keys: `prefix` (10 chars, unique, shown as `crm_<prefix>_…`), `secret_hash` (SHA-256 of the whole token — the token itself is never stored), `read_only`, `expires_at`, `last_used_at`, `revoked_at/by`. The runtime role may only revoke. `app_authenticate_api_key(prefix, hash)` (SECURITY DEFINER) resolves a key to its owner and company, only while the owner is an active member and the user is active. |
| `webhooks` | Endpoint `url`, `events text[]` (`lead.created`, `customer.updated`, …), encrypted signing `secret_enc`, `is_active`, `failure_streak`, `disabled_reason`, soft delete. |
| `webhook_deliveries` | One row per event and endpoint: payload, status (pending, sending, succeeded, failed), attempts, `next_attempt_at`, last HTTP status/error, duration. Retries after 1m, 5m, 30m, 2h, 6h, 12h and fails after 7 attempts; 10 failures in a row switch the endpoint off. Finished rows are pruned after 30 days. |
| `messaging_providers` | One per company and channel (`sms`, `whatsapp`): `twilio` or `meta_whatsapp`, label, non-secret `settings`, encrypted token, test result. |
| `outbound_messages` | SMS/WhatsApp log: record link, E.164 `to_number`, body (1–1600), status (queued, sending, sent, failed), provider message id, error, sender. Kept when the provider is disconnected (`provider_id` set null). |
| `imports` | Import history: entity, file name, totals (created, skipped, rejected) and the row problems. |

Workers claim deliveries and messages with `app_claim_webhook_deliveries` / `app_claim_outbound_messages` (2-minute lease) and finish them with `app_finish_*`. Webhook requests carry `X-Ledger-Signature: t=<unix>,v1=<hex HMAC-SHA256(secret, "t.body")>`; URLs must be https and resolve to public addresses (checked again at send time, the connection pinned to the checked address, no redirects).

An API key acts as its owner in one company with at most the owner's permissions; read-only keys refuse anything but GET/HEAD; keys cannot reach account or company-switching endpoints, nor the assistant. Rate limit 600 requests/minute per key.

Permissions: `integrations.api_keys.create` (admins, managers), `integrations.api_keys.manage`, `integrations.webhooks.manage`, `integrations.providers.configure` (admins), `integrations.messages.create` (admins company, managers branch, employees own records), `crm.imports.create` (admins, managers), `crm.leads.export` / `crm.customers.export` (admins company, managers branch). Imports and exports are audited (`crm.imported`, `crm.leads.exported`, `crm.customers.exported`).

## Implemented (Phase 12a — hardening)

| Object | Purpose |
|---|---|
| `audit_logs` (partitioned) | Now `PARTITION BY RANGE (occurred_at)` with monthly partitions `audit_logs_YYYY_MM` and a default partition; primary key `(id, occurred_at)`. Same append-only RLS policies and grants. Existing rows were moved in the migration. |
| `app_ensure_audit_partitions(months_ahead, from)` | Creates the monthly partitions up to N months ahead and moves any matching rows out of the default partition. Housekeeping keeps 3 months ready. |
| `companies.audit_retention_days` | 365–3650, default 2555 (7 years); edited in Company settings → Records. |
| `app_prune_audit_logs()` | Deletes each company's entries older than its retention, platform (company-less) entries older than 7 years, and drops monthly partitions older than 10 years. |
| `idempotency_keys` | `(scope, key)` → request hash, stored status, content type and body (≤ 1 MB) of the first response; 24-hour lifetime. Scope is the API key or the signed-in user. `app_idempotency_begin` returns `started`, `replay`, `running` or `mismatch` (an in-flight entry is freed after 5 minutes); `app_idempotency_finish` / `_abort` / `app_prune_idempotency_keys()`. Only the runtime role's SECURITY DEFINER functions touch it. |
| `webhooks.key_id`, `messaging_providers.key_id` | Which data-encryption key sealed the secret (MFA and compensation already recorded it). `crm-api rotate-keys` re-seals rows whose `key_id` is not the current key, 200 at a time with `FOR UPDATE SKIP LOCKED`. |
| `app_queue_depths()` | Depth and age of the oldest pending item for `workflow_runs`, `webhook_deliveries`, `outbound_messages`, `notification_emails`, `storage_trash`; exported as `crm_queue_depth` / `crm_queue_oldest_seconds`. |
| `app_scope_permits()` | Now an inlinable SQL expression: for an unrestricted company-wide coverage the planner folds the check to `true` (no per-row work, index-only scans possible); other coverages fall through to the unchanged `app_scope_check()`. |
| `app_prune_operational_logs()` | Deletes sign-in history and finished workflow runs (with their step logs) older than 180 days; runs that raised an approval request are kept. |

`crm-api verify` checks that every applied migration matches the binary, that every table with a `company_id` has row-level security enabled (partitions inherit it from their parent), that the runtime role exists, and that every encrypted value opens with the configured keys.

## Phase 12b — offline sync (no schema changes)

Offline sync needs nothing new in the database. It relies on two existing mechanisms:

- **Record `version` columns.** A queued edit carries the version it was based on, and the API answers `409` if the record moved on. The client then merges against the current record.
- **The `idempotency_keys` table from 12a.** Every queued write carries an `Idempotency-Key`, so a write that reached the server before the connection dropped is not applied twice when it is retried.

## Retention

* `audit_logs`: per company, 1–10 years (default 7); platform entries 7 years; monthly partitions older than 10 years are dropped.
* `login_events`, finished `workflow_runs` and their `workflow_step_logs`: 180 days (runs with approval requests are kept).
* `webhook_deliveries`: finished deliveries 30 days. Read `notifications`: 180 days. `idempotency_keys`: 24 hours.
* All of the above run in the API's housekeeping pass every 10 minutes.
* Soft-deleted business records stay recoverable until an administrator restores them; an automatic purge window is not implemented yet.
