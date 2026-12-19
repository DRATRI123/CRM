# Ledger — Multi-Company CRM & Business Platform

A business operating system for groups of companies: CRM, sales, HR, projects, no-code customisation, automation and AI, with strict per-company data isolation.

**Status:** All twelve phases complete. See [docs/ROADMAP.md](docs/ROADMAP.md); to run it for real, [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md); the security review is in [docs/SECURITY.md](docs/SECURITY.md).

| Path | What |
|---|---|
| `backend/` | Core API — Rust, Axum, Tokio, SQLx, PostgreSQL (RLS) |
| `services/intelligence/` | AI / analytics / documents — Python, FastAPI |
| `frontend/` | Web app & PWA — Next.js, React, TypeScript, Tailwind |
| `infra/` | Docker Compose, PostgreSQL bootstrap, backups & restore drill, load test, Prometheus/Grafana |
| `docs/` | [Architecture](docs/ARCHITECTURE.md) · [Database](docs/DATABASE.md) · [Design system](docs/DESIGN_SYSTEM.md) · [Roadmap](docs/ROADMAP.md) · [Runbooks](docs/RUNBOOKS.md) |

## Windows: one file

Double-click **`run-crm.bat`**. It does the following:
1. Installs Docker Desktop with winget if it is missing. The first time, restart Windows, open Docker Desktop once to accept its terms, and run the file again.
2. Starts Docker if it is not running.
3. Creates `.env` with long random secrets, and optionally asks for an Anthropic API key for the assistant.
4. Builds and starts the whole platform: database, storage, API, intelligence service and web app.
5. Waits until it answers, then opens http://localhost:3000.

The first build takes 10–20 minutes; later starts are quick. Give Docker Desktop at least 4 GB of memory.

| Command | What |
|---|---|
| `run-crm.bat` | Install what is missing, build, start, open the browser |
| `run-crm.bat stop` | Stop everything (data is kept) |
| `run-crm.bat status` / `logs` | What is running / follow the logs |
| `run-crm.bat update` | `git pull`, rebuild and restart |
| `run-crm.bat reset` | Delete all data and secrets (asks you to type DELETE) |

Keep `.env` safe. The database was created with its passwords, so the script refuses to make new secrets while old data exists.

### Windows without Docker

Double-click **`run-crm-local.bat`**. It does the following:
1. Downloads whatever is missing straight from the publishers; winget and Docker are not needed. Node.js (checksum-checked), PostgreSQL 16 and Python 3.13 go into `.local\tools` for this project only.
2. Downloads the ready-made Windows build of the API and web app (checksum-checked). GitHub builds it from this repository on every push (`.github/workflows/windows-bundle.yml`, release `windows-latest`), so your PC does not need Rust, the C++ build tools or a long build.
3. Creates its own database on port 5433, so it does not clash with another PostgreSQL.
4. Runs each service in its own minimized window, then opens http://localhost:3000.

The first run takes about 5–10 minutes, mostly downloads; later starts take seconds. Only if the ready-made build cannot be downloaded does it build from source, which installs Rust and the Microsoft C++ build tools (Windows asks for permission) and takes 20–40 minutes; `set CRM_BUILD_FROM_SOURCE=1` before running forces that.

Everything it creates stays in the `.local` folder: downloaded tools and app, database, uploaded files, settings with generated secrets, and logs. It takes the same commands as `run-crm.bat` (`stop`, `status`, `logs`, `update`, `reset`). `update` gets the latest code and ready-made build; `reset` keeps the downloaded tools and app. Redis and S3 are not needed this way: rate limits are kept in memory and files on disk.

## Run everything with Docker

```bash
cp .env.example .env        # then replace every change-me value
docker compose -f infra/docker-compose.yml --env-file .env up --build
```

Web: http://localhost:3000 · API: http://localhost:8080 (OpenAPI at `/api/openapi.json`) · Intelligence: http://localhost:8090

Add `--profile observability` for Prometheus (http://localhost:9090, with the alert rules) and Grafana (http://localhost:3001, dashboard **CRM → CRM API**; sign in as `admin` with `GRAFANA_ADMIN_PASSWORD`).

## Operations

| Command | What |
|---|---|
| `crm-api migrate` | Apply migrations (owner role, `MIGRATION_DATABASE_URL`) |
| `crm-api verify` | Check migrations, row-level security on every company table, the runtime role and that every encrypted value opens; prints JSON, exits non-zero on failure |
| `crm-api rotate-keys [--check]` | Re-seal encrypted values with the current data key (or only count them per key) |
| `crm-api health` | Exit 0 if the API on this machine answers `/health/live` (the container healthcheck) |
| `infra/backup/backup.sh` | Consistent compressed dump + checksum, retention, optional S3 copy |
| `infra/backup/restore-drill.sh` | Restore the latest dump into a scratch database, verify it, report the time |
| `infra/loadtest/loadtest.py` | Load test with p50/p95/p99 and error-rate thresholds |

Procedures (deploy, rollback, key rotation, incidents) are in [docs/RUNBOOKS.md](docs/RUNBOOKS.md).

## Production

Tag a release (`git tag v1.0.0 && git push --tags`): the release workflow publishes `crm-api`, `crm-web` and `crm-intelligence` images to the GitHub Container Registry. `infra/production` runs them on one host behind Caddy (automatic HTTPS, one domain for the app and its API). Step by step: [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md).

## Working offline

People can turn on offline use per device (**Offline & sync** in the user menu). The app then opens without a network (a service worker keeps its pages), records they open are kept on the device, and **Download my work** fetches their leads, customers and open tasks ahead of time. Edits, notes, task status changes and comments made offline wait on the device and are sent when the connection returns. If someone else changed the same record meanwhile, fields only one side changed are merged; for a field both changed, the person chooses which value to keep. Signing out removes everything kept on the device.

## Local development

**Prerequisites:** Rust (stable), Python 3.12+, Node 22, PostgreSQL 16.

```bash
# 1. Database roles (once)
psql -U postgres -c "CREATE ROLE crm_owner LOGIN CREATEROLE PASSWORD 'crm_owner'" \
                 -c "CREATE ROLE crm_app LOGIN NOBYPASSRLS PASSWORD 'crm_app'" \
                 -c "GRANT crm_app TO crm_owner WITH ADMIN OPTION" \
                 -c "CREATE DATABASE crm OWNER crm_owner" \
                 -c "CREATE DATABASE crm_test OWNER crm_owner"

# 2. Core API
cd backend
export JWT_SECRET=$(openssl rand -hex 32) DATA_ENCRYPTION_KEY=$(openssl rand -base64 32)
DATABASE_URL=postgres://crm_app:crm_app@localhost/crm \
MIGRATION_DATABASE_URL=postgres://crm_owner:crm_owner@localhost/crm cargo run -- migrate
DATABASE_URL=postgres://crm_app:crm_app@localhost/crm cargo run   # API + workflow worker

# 3. Intelligence service
cd services/intelligence
python -m venv .venv && .venv/bin/pip install -e '.[dev]'
INTELLIGENCE_INTERNAL_SECRET=$(openssl rand -hex 32) .venv/bin/uvicorn --factory app.main:create_app --port 8090

# 4. Web
cd frontend && npm install && npm run dev
```

## Tests

```bash
# Rust (integration tests need the two test URLs; they are skipped otherwise)
cd backend
TEST_MIGRATION_DATABASE_URL=postgres://crm_owner:crm_owner@localhost/crm_test \
TEST_DATABASE_URL=postgres://crm_app:crm_app@localhost/crm_test cargo test
cargo clippy --all-targets -- -D warnings

cd services/intelligence && .venv/bin/pytest && .venv/bin/ruff check .
cd frontend && npm test && npm run build
```

## Using the API from scripts

Create a key under **Integrations → API keys** (shown once), then send it as a bearer token. The key knows its company, so `X-Company-Id` is optional; it acts with your permissions only, and read-only keys refuse writes. Every endpoint is described at `/api/openapi.json`.

```python
import requests

API = "http://localhost:8080/api/v1"
s = requests.Session()
s.headers["Authorization"] = "Bearer crm_…"

leads = s.get(f"{API}/leads", params={"status": "all", "per_page": 100}).json()["data"]
csv_bytes = s.get(f"{API}/customers/export", params={"status": "active"}).content
```

Send an `Idempotency-Key` header (any unique string up to 255 characters, e.g. a UUID) on `POST`, `PUT`, `PATCH` and `DELETE` to make retries safe: for 24 hours, repeating the same request with the same key returns the first response (marked `Idempotent-Replayed: true`) instead of acting twice; reusing a key for a different request is refused with `422`, and while the first is still running with `409`.

```python
import uuid
r = s.post(f"{API}/leads", json={"full_name": "Asha Patel"}, headers={"Idempotency-Key": str(uuid.uuid4())})
```

Webhooks post JSON with `X-Ledger-Event`, `X-Ledger-Delivery` and `X-Ledger-Signature: t=<unix>,v1=<hex>`, where `v1` is HMAC-SHA256 of `"<t>.<raw body>"` with the endpoint's signing secret; reject timestamps older than a few minutes. Answer with any 2xx within 10 seconds; failures are retried for about a day.

## Configuration

| Variable | Service | Default |
|---|---|---|
| `DATABASE_URL` | api | required — runtime role `crm_app` |
| `MIGRATION_DATABASE_URL` | api `migrate` | required for migrations — owner role |
| `APP_ENV` | api | `development` (`test`, `production`) |
| `BIND_ADDR` | api | `0.0.0.0:8080` |
| `CORS_ALLOWED_ORIGINS` | api | `http://localhost:3000` (comma-separated; https only in production) |
| `LOG_FORMAT` | api | `pretty` in dev, `json` in production |
| `DATABASE_MAX_CONNECTIONS`, `REQUEST_TIMEOUT_SECS`, `MAX_BODY_BYTES` | api | `20`, `30`, `2097152` |
| `JWT_SECRET` | api | required, ≥ 32 bytes — signs access tokens |
| `DATA_ENCRYPTION_KEY` / `DATA_ENCRYPTION_KEY_ID` | api | required, base64 of 32 bytes — AES-256-GCM for MFA secrets, salaries and integration secrets / `k1` |
| `DATA_ENCRYPTION_PREVIOUS_KEYS` | api | unset — `id:base64,…` older keys that can still open values during a [rotation](docs/RUNBOOKS.md#rotate-the-data-encryption-key) |
| `METRICS_TOKEN` | api | unset — bearer token for `/metrics` (≥ 24 chars); without it `/metrics` is open outside production and hidden in production |
| `REDIS_URL` | api | optional in dev (in-memory rate limits); required in production |
| `SMTP_URL`, `MAIL_FROM` | api | unset → emails are logged (dev); required in production |
| `WORKFLOW_WORKER` | api | on — `serve` also runs the workflow worker; set `off` and run `crm-api worker` (any number) to scale it separately |
| `PUBLIC_WEB_URL` | api | `http://localhost:3000` — base for links in emails |
| `ACCESS_TOKEN_TTL_SECS`, `SESSION_TTL_DAYS` | api | `900`, `30` |
| `MAX_FAILED_LOGINS`, `LOCKOUT_MINUTES` | api | `5`, `15` |
| `ALLOW_SIGNUP`, `SECURE_COOKIES` | api | `true`, `false` (forced on in production) |
| `TRUST_PROXY`, `TRUSTED_PROXY_HOPS` | api | `false`, `1` — behind reverse proxies, read the client address from `X-Forwarded-For`, counting this many of our proxies from the right (entries further left are client-supplied and ignored) |
| `INTELLIGENCE_INTERNAL_SECRET` | intelligence, api | required by the service, ≥ 32 chars; the api uses the same value to sign internal calls |
| `INTELLIGENCE_URL` | api | unset → forecasts answer 503 with a clear message; e.g. `http://localhost:8090` |
| `ANTHROPIC_API_KEY` | intelligence | unset → the assistant page explains it is off; everything else works |
| `INTELLIGENCE_CORE_API_URL` | intelligence | `http://127.0.0.1:8080` — where assistant tools call the core API back |
| `INTELLIGENCE_ASSISTANT_MODEL`, `INTELLIGENCE_ASSISTANT_EFFORT`, `INTELLIGENCE_ASSISTANT_MAX_ROUNDS` | intelligence | `claude-opus-5-5`, `medium`, `8` |
| `STORAGE_BACKEND` | api | `fs` (files under `STORAGE_DIR`, default `./data/files`; required in production) or `s3` |
| `S3_ENDPOINT`, `S3_BUCKET`, `S3_REGION`, `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY` | api | for `s3`: any S3-compatible store (AWS, MinIO, R2), path-style; https in production; region `us-east-1` |
| `MAX_UPLOAD_BYTES` | api | `26214400` (25 MB) per document upload or import file |
| `WEBHOOKS_ALLOW_PRIVATE_NETWORKS` | api | `true` outside production, `false` in production: lets webhooks target http and private addresses (local testing only) |
| `TWILIO_API_BASE`, `WHATSAPP_API_BASE` | api | `https://api.twilio.com`, `https://graph.facebook.com/v21.0`; override only for a sandbox (https in production) |
| `NEXT_PUBLIC_API_URL` | web | `http://localhost:8080`; empty = the API is on the web app's own origin (production behind Caddy). Set at build time |
| `BUILD_ID` | web | a timestamp — names the build so the offline service worker refreshes its saved pages on each deploy |
