# Ledger — Multi-Company CRM & Business Platform

A business operating system for groups of companies: CRM, sales, HR, projects, no-code customisation, automation and AI, with strict per-company data isolation.

**Status:** Phase 1 (architecture & foundation) complete. See [docs/ROADMAP.md](docs/ROADMAP.md).

| Path | What |
|---|---|
| `backend/` | Core API — Rust, Axum, Tokio, SQLx, PostgreSQL (RLS) |
| `services/intelligence/` | AI / analytics / documents — Python, FastAPI |
| `frontend/` | Web app & PWA — Next.js, React, TypeScript, Tailwind |
| `infra/` | Docker Compose, PostgreSQL bootstrap |
| `docs/` | [Architecture](docs/ARCHITECTURE.md) · [Database](docs/DATABASE.md) · [Design system](docs/DESIGN_SYSTEM.md) · [Roadmap](docs/ROADMAP.md) |

## Run everything with Docker

```bash
cp .env.example .env        # then replace every change-me value
docker compose -f infra/docker-compose.yml --env-file .env up --build
```

Web: http://localhost:3000 · API: http://localhost:8080 (OpenAPI at `/api/openapi.json`) · Intelligence: http://localhost:8090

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
| `DATA_ENCRYPTION_KEY` / `DATA_ENCRYPTION_KEY_ID` | api | required, base64 of 32 bytes — AES-256-GCM for MFA secrets / `k1` |
| `REDIS_URL` | api | optional in dev (in-memory rate limits); required in production |
| `SMTP_URL`, `MAIL_FROM` | api | unset → emails are logged (dev); required in production |
| `WORKFLOW_WORKER` | api | on — `serve` also runs the workflow worker; set `off` and run `crm-api worker` (any number) to scale it separately |
| `PUBLIC_WEB_URL` | api | `http://localhost:3000` — base for links in emails |
| `ACCESS_TOKEN_TTL_SECS`, `SESSION_TTL_DAYS` | api | `900`, `30` |
| `MAX_FAILED_LOGINS`, `LOCKOUT_MINUTES` | api | `5`, `15` |
| `ALLOW_SIGNUP`, `SECURE_COOKIES`, `TRUST_PROXY` | api | `true`, `false` (forced on in production), `false` |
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
| `NEXT_PUBLIC_API_URL` | web | `http://localhost:8080` |
