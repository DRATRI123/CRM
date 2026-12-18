# Runbooks

Operating procedures for a production installation. Every command below exists in this repository; nothing here relies on a hosted service you do not control. The alert rules in `infra/observability/alerts.yml` link to the sections below.

- [Daily health](#daily-health)
- [Deploy a new version](#deploy-a-new-version)
- [Roll back](#roll-back)
- [Backups](#backups)
- [Restore drill](#restore-drill)
- [Restore after data loss](#restore-after-data-loss)
- [Rotate the data-encryption key](#rotate-the-data-encryption-key)
- [Rotate other secrets](#rotate-other-secrets)
- [API down or erroring](#api-down-or-erroring)
- [Database unreachable](#database-unreachable)
- [Slow requests](#slow-requests)
- [Background queue backlog](#background-queue-backlog)
- [A customer's webhook was disabled](#a-customers-webhook-was-disabled)
- [Someone is locked out or rate limited](#someone-is-locked-out-or-rate-limited)
- [Audit log retention](#audit-log-retention)
- [Security incident](#security-incident)
- [Load test](#load-test)

---

## Daily health

| Check | Where | Healthy |
|---|---|---|
| Liveness / readiness | `GET /health/live`, `GET /health/ready` | `200`; ready reports `"database":"ok"` |
| Errors, latency, pool, queues | Grafana → **CRM → CRM API** | 5xx < 0.5 %, p95 < 300 ms, idle connections > 0, oldest queued item < 5 min |
| Backups | `BACKUP_DIR` (and the S3 copy) | one dump per day, each with a `.sha256` |
| Data integrity | `crm-api verify` | `"ok": true` |

`/metrics` needs `Authorization: Bearer $METRICS_TOKEN` in production (it answers 404 there when no token is set). Outside production it is open, for local Prometheus.

## Deploy a new version

Migrations only ever add: new tables, nullable or defaulted columns, new functions. The previous release keeps working against a migrated database, so a deploy is:

1. **Back up** (see [Backups](#backups)); keep the path of the dump.
2. **Migrate** once, with the owner role: `MIGRATION_DATABASE_URL=… crm-api migrate`. It takes an advisory lock, so a second runner waits and then does nothing.
3. **Verify**: `crm-api verify` must print `"ok": true`.
4. **Roll the API** instances one at a time. Send traffic to an instance only once it answers `/health/ready`; no request runs longer than `REQUEST_TIMEOUT_SECS`.
5. **Roll the workers** (`crm-api worker`, or `serve` with `WORKFLOW_WORKER` on). Jobs are claimed with `FOR UPDATE SKIP LOCKED`, so old and new workers can overlap.
6. **Watch** the dashboard for 15 minutes: the 5xx rate, p95 and queue depth should not move.

## Roll back

- **Application:** redeploy the previous image or binary. Because migrations are additive, the previous release runs against the newer schema; do not try to reverse migrations by hand.
- **A migration itself is wrong:** write a new forward migration that corrects it, test it on a restored copy (see [Restore drill](#restore-drill)), then deploy it as usual.
- **Data was damaged:** see [Restore after data loss](#restore-after-data-loss).

## Backups

`infra/backup/backup.sh` writes a compressed, consistent `pg_dump` (custom format, `--serializable-deferrable`), a SHA-256 checksum and a table of contents check; it deletes dumps older than `BACKUP_KEEP_DAYS` and, with `BACKUP_S3_URI`, copies each dump off the machine with the AWS CLI.

```bash
BACKUP_DATABASE_URL=postgres://crm_owner:…@db/crm \
BACKUP_DIR=/var/backups/crm BACKUP_KEEP_DAYS=14 \
BACKUP_S3_URI=s3://acme-crm-backups/prod \
infra/backup/backup.sh
```

Run it daily from cron or a scheduled job, plus before every deploy. Use PostgreSQL's WAL archiving (or your provider's point-in-time recovery) as well if you need to lose less than a day.

Files (documents, imports) live in the object store, not in the dump. Turn on versioning for the bucket and replicate it, or copy `STORAGE_DIR` with the dump when `STORAGE_BACKEND=fs`.

The dump contains ciphertext only. **Keep the encryption keys separately from the backups** (a secrets manager); a dump without its keys cannot reveal MFA secrets, salaries or integration secrets, and cannot be fully restored either.

## Restore drill

Run monthly and after every key rotation. It proves the latest dump restores and that the keys you hold open every encrypted value.

```bash
export DATA_ENCRYPTION_KEY=… DATA_ENCRYPTION_KEY_ID=… JWT_SECRET=…   # as for serve
RESTORE_ADMIN_URL=postgres://postgres:…@db/postgres \
RESTORE_OWNER_URL=postgres://crm_owner:…@db \
CRM_API=/usr/local/bin/crm-api \
infra/backup/restore-drill.sh            # or: restore-drill.sh /path/to/crm-….dump
```

It checks the checksum, restores into a new `crm_restore_<time>` database, runs `crm-api verify` against it, prints how long the restore and the check took, and drops the scratch database (keep it with `KEEP=1`). The time it prints is your recovery time at the current size; record it.

## Restore after data loss

1. Stop writes: scale the API and workers to zero, or put the load balancer in maintenance.
2. Pick the dump from before the damage (or a point in time with WAL archiving).
3. Restore it into a **new** database with the drill script and `KEEP=1`; check the data there.
4. Point `DATABASE_URL` / `MIGRATION_DATABASE_URL` at the restored database (or rename databases while nothing is connected), run `crm-api migrate` and `crm-api verify`.
5. Start the API and workers; watch the dashboard.
6. Tell affected companies what window was lost. The audit log of the restored copy shows the last change it holds.

## Rotate the data-encryption key

MFA secrets, salaries, webhook signing secrets and messaging-provider secrets are sealed with AES-256-GCM. Each row records the id of the key that sealed it, and the API can read rows sealed with any key in `DATA_ENCRYPTION_PREVIOUS_KEYS`. Rotation never needs downtime.

1. Generate a key: `openssl rand -base64 32`. Pick a new id, e.g. `k2` (letters, digits, `-`, `_`; up to 32).
2. Change the configuration of **every** API and worker instance:
   - `DATA_ENCRYPTION_KEY` = the new key, `DATA_ENCRYPTION_KEY_ID` = `k2`
   - `DATA_ENCRYPTION_PREVIOUS_KEYS` = `k1:<old base64 key>` (comma-separate older ones)
3. Roll the instances. New and edited secrets are now sealed with `k2`; old rows still open.
4. Re-seal the old rows: `crm-api rotate-keys`. It works in batches, skips rows another process holds, and prints the count per table before and after. `crm-api rotate-keys --check` only prints the counts.
5. `crm-api verify` must print `"ok": true`, and `rotate-keys --check` must show every row under `k2`.
6. Take a backup, then run the [restore drill](#restore-drill) **with only the new key** configured.
7. Remove the old key from `DATA_ENCRYPTION_PREVIOUS_KEYS` and roll the instances again. Keep the old key in the secrets manager until every backup sealed with it has expired (`BACKUP_KEEP_DAYS`).

If `rotate-keys` reports `unreadable` ids, those rows were sealed with a key you no longer configure. Nothing was changed for them. Add the missing key to `DATA_ENCRYPTION_PREVIOUS_KEYS` and run it again; if the key is lost, the people affected must re-enrol MFA, and the secret for that webhook or provider must be set again.

## Rotate other secrets

| Secret | Effect of changing it | Steps |
|---|---|---|
| `JWT_SECRET` | All access tokens become invalid; sessions survive (the next refresh issues a new token) | Change it on every instance and roll them |
| `INTELLIGENCE_INTERNAL_SECRET` | API ↔ intelligence calls fail until both match | Change it on both services and roll them together |
| `METRICS_TOKEN` | Prometheus scrapes fail until updated | Update the Prometheus credentials file first, then the API |
| Database passwords | — | `ALTER ROLE crm_app PASSWORD …`, update `DATABASE_URL`, roll the instances |
| A customer's API key | Done in the app: **Integrations → API keys → Revoke** | — |
| A webhook signing secret | Done in the app: **Integrations → Webhooks → Rotate secret** | The receiver must accept the new secret |

## API down or erroring

1. `GET /health/live` answers but `/health/ready` does not → [Database unreachable](#database-unreachable).
2. Neither answers → the process is down. Look at its logs (`LOG_FORMAT=json`): a configuration error at startup names the variable. Restart it.
3. Many 5xx → in Grafana, **Requests by status** and **Busiest routes** show which route. Every response carries an `x-request-id` header, and error bodies repeat it as `request_id`; search the logs for it.
4. If the errors started with a deploy, [roll back](#roll-back).

## Database unreachable

`crm_database_up` is 0 or `/health/ready` reports the database as failing.

1. Check PostgreSQL itself (`pg_isready`, disk space, the provider's status).
2. Check connections: `SELECT usename, state, count(*) FROM pg_stat_activity GROUP BY 1, 2;`. Each API instance holds at most `DATABASE_MAX_CONNECTIONS` (default 20); instances × 20 + workers + headroom must stay below `max_connections`.
3. When the database is back, the pool reconnects by itself; no restart is needed.

## Slow requests

1. Grafana → **Slowest routes (p95)** names the route.
2. **Database pool**: if idle connections stay at 0, requests queue for a connection. Raise `DATABASE_MAX_CONNECTIONS` (within PostgreSQL's limit) or add instances.
3. In PostgreSQL, `SELECT query, mean_exec_time, calls FROM pg_stat_statements ORDER BY total_exec_time DESC LIMIT 20;` (with the extension on) shows the costly statements; `EXPLAIN (ANALYZE, BUFFERS)` them.
4. Lists use the record-scope check `app_scope_permits`. It costs nothing for people with company-wide access and a few microseconds a row for owner, team, branch or department scopes. Very large companies where most people have a narrow scope benefit from indexes on `owner_user_id` / `branch_id` for the busiest tables.

## Background queue backlog

`crm_queue_depth` / `crm_queue_oldest_seconds` per queue:

| Queue | Worked by | If it grows |
|---|---|---|
| `workflow_runs` | workflow worker | Add `crm-api worker` instances; look for a workflow that loops (Automation → run history) |
| `webhook_deliveries` | webhook sender | A receiver is slow or down; deliveries retry with backoff for about a day, then the endpoint is disabled |
| `outbound_messages` | SMS/WhatsApp sender | The provider is failing; the message log in the app shows its error |
| `notification_emails` | mailer | Check `SMTP_URL` and the provider |
| `storage_trash` | housekeeping (every 10 min) | Check the object store's credentials and reachability |

## A customer's webhook was disabled

Each delivery is retried with growing delays for about a day. When 10 deliveries in a row have used up their retries, the endpoint is switched off and the webhook list shows why. Once the receiver works again, an administrator opens **Integrations → Webhooks**, uses **Send test**, then switches the endpoint back on, which clears its failure count. Deliveries that already gave up are not replayed.

## Someone is locked out or rate limited

- Too many failed logins lock an account for `LOCKOUT_MINUTES`; it unlocks by itself, or after a password reset.
- Registration, login, password reset and MFA have per-IP and per-account limits (Redis keys `rl:*`). Behind a load balancer set `TRUST_PROXY=true`, or every user shares the balancer's IP.
- API keys are limited to 600 requests a minute each; past that they get `429` until the minute is over.

## Audit log retention

The audit log is partitioned by month. The housekeeping job keeps three months of partitions ready ahead of time, deletes each company's entries older than its retention (Company settings → Records; 1–10 years, default 7), keeps platform entries for 7 years, and drops monthly partitions older than 10 years. Nothing else ever deletes or edits audit entries.

## Security incident

1. **Contain:** revoke affected API keys (Integrations → API keys) and sign-ins. A person can sign out each device under **Account → Security → Signed-in devices**; to end all of someone's sign-ins at once, as the owner role run `UPDATE sessions SET status = 'revoked', revoked_at = now(), revoke_reason = 'incident' WHERE user_id = … AND status = 'active';` (their access tokens lapse within `ACCESS_TOKEN_TTL_SECS`). Switch off compromised webhooks and rotate any secret that may have leaked (see above).
2. **Preserve:** take a backup now and keep it apart from the rotation; keep the logs.
3. **Investigate:** the audit log (**Organisation → Activity**, or the `audit_logs` table by `actor_user_id`, `ip_address`, `request_id`) records who changed what, when and from where.
4. **Recover** from a dump if data was altered (see [Restore after data loss](#restore-after-data-loss)).
5. **Notify** affected companies and, where the law requires it, the regulator, within the required time.

## Load test

`infra/loadtest/loadtest.py` (Python standard library only) signs up a throw-away user, creates a company, seeds leads and drives a mix of lists, searches, detail views, creates (with `Idempotency-Key`) and notification reads from many threads. It prints p50/p95/p99 and the error rate per scenario and exits 1 when a threshold is missed.

```bash
python3 infra/loadtest/loadtest.py --base https://staging.example.com \
    --concurrency 32 --duration 120 --seed 2000 --p95-ms 300 --p99-ms 1000 --json result.json
```

Run it against staging, never production. Registration is limited to 10 an hour per IP, so reuse the printed user with `--email/--password/--company` between runs.
