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

### Windows: the installer (easiest)

Download **`LedgerCRM-Setup.exe`** from the repository's Releases page (release `windows-latest`) and run it. It installs for your Windows user only, with no administrator rights and no other programs to install. It adds **Ledger CRM** to the Start menu and, if you tick it, to the desktop.

Click **Ledger CRM** to start it. One window opens: it shows "Starting Ledger CRM" with what it is doing, then the app itself appears in the same window. The first start creates the database and takes a minute or two; later starts take a few seconds. Close the window (or **Ledger CRM → Quit**) to stop everything; it says "Stopping" while the database shuts down safely. Its menu has **Server setup** (email, Google sign-in, AI key), **Help & guide**, and the data and logs folders. If something stops it from starting, the window shows what went wrong with **Try again** and **Open the logs folder**.

The window is a small Rust program built with [Tauri](https://tauri.app) (`desktop-app/`, `LedgerCRM.exe`). It uses Windows' built-in WebView2 (part of Windows 10 and 11) and runs the console launcher below with no console window. Links to other sites open in your normal browser. **Ledger CRM (console window)** in the Start menu starts the console launcher instead: a small window shows that it is running and the app opens in Edge or Chrome; keep it open while you work, press Enter in it to open the app again, and close it (or type `q` and Enter) to stop. **Stop Ledger CRM** in the Start menu stops either one.

Your data, settings and logs live in `%LOCALAPPDATA%\LedgerCRM` (Start menu: **Ledger CRM data folder**). Installing a newer version, or uninstalling, keeps them.

### Windows without Docker, from this folder

Double-click **`run-crm-local.bat`**. It does the following:
1. Downloads **one** ready-made package (about 140 MB, checksum-checked) with the API, the web app, Node.js, Python with the AI service installed, PostgreSQL 16 and the Microsoft C++ runtime. GitHub builds it from this repository on every push (`.github/workflows/windows-bundle.yml`, release `windows-latest`). Nothing is installed into Windows, and nothing asks for permission.
2. Starts everything **in that same window** with the launcher (`desktop/`, `ledger-crm.exe`): its own database on port 5433, the API, the AI service and the web app, hidden in the background. Then it opens http://localhost:3000. Close the window to stop.

The first run takes the download plus a minute or two; later starts take seconds. If the package cannot be downloaded, it fetches each tool from its publisher instead, and as a last resort builds from source (Rust and the Microsoft C++ build tools, 20–40 minutes). `set CRM_BUILD_FROM_SOURCE=1` before running forces a build from source.

Everything it creates stays in the `.local` folder: tools, app, database, uploaded files, settings with generated secrets, and logs. It takes the same commands as `run-crm.bat` (`stop`, `status`, `logs`, `update`, `reset`, `email`). `update` gets the latest code and the smaller app-only package (about 30 MB); `reset` keeps the tools and app. Redis and S3 are not needed this way: rate limits are kept in memory and files on disk.

### Set up email, Google sign-in and AI inside the app

Everything is set up inside the app; nothing needs a command window. After the first sign-in, the Home page shows **Connect your services** with Email, Google sign-in and AI assistant; each opens its own tab of **Server setup** (also in the menu under *Account*, in the desktop app's *Ledger CRM* menu, and on *Integrations → Setup*):

- **Email**: choose Gmail, Outlook, Yahoo, Zoho or another server, enter the mailbox address, its password (a Gmail *App Password*) and a test address. **Save and send test** sends the test first and saves only if it went out, so a wrong password shows straight away.
- **Sign in with Google**: the page shows the redirect URI to paste into Google Cloud and takes the Client ID and secret. Saving asks Google to confirm the pair, so a wrong or mistyped secret is refused with a message saying so. Under *If Google sign-in still does not work* the page lists the usual causes: your Gmail not added as a test user on the OAuth consent screen ("Access blocked"), the "Google hasn't verified this app" warning (normal for your own app: *Advanced → Go to*), and a redirect URI that does not match exactly.
- **AI assistant**: paste an Anthropic API key. Saving asks Anthropic to confirm it.

Every save is checked with the service first (the email login with the mail server too, even without a test address) and nothing is saved if the check fails. If the computer is offline, **Save without checking** appears under the error.

The changes apply within a minute with no restart. Passwords and keys are stored encrypted with `DATA_ENCRYPTION_KEY` (and included in `rotate-keys`), are never shown again, and win over the same settings in the settings file; **Remove** goes back to the file. Only the server administrator sees the page: the first account created on the server becomes the administrator when it signs in. To make another account one, run `crm-api make-admin someone@example.com` where the API runs (with its settings loaded).

The settings-file and command-line ways below are only needed on a server without a browser.

### Sending email

The CRM emails password resets, team invitations, reminders and approval requests through any email account (SMTP). Until you set one up, those emails only go to the API log.

Run **`run-crm-local.bat email`** (or `run-crm.bat email` with Docker; with the installer, **Set up email for Ledger CRM** in the Start menu) and answer the questions: the address to send from, its password and the name people see. Gmail, Yahoo and Zoho servers are filled in for you; for any other provider, give its SMTP server and port (465 or 587). It saves the settings, sends you a test email and restarts the CRM. Run it again to change them.

**Gmail:** use an *App Password*, not your normal password. Turn on 2-Step Verification for the account, then create one at https://myaccount.google.com/apppasswords and paste its 16 letters. A Gmail account sends up to about 500 emails a day; for more, use your domain's mail service or a sending service such as Amazon SES, SendGrid or Brevo (their SMTP settings work the same way).

The settings are `SMTP_URL` and `MAIL_FROM` (in `.local\settings.env`, or `.env` with Docker), for example `SMTP_URL=smtps://you%40gmail.com:apppassword@smtp.gmail.com:465` and `MAIL_FROM=My Clinic <you@gmail.com>`. `crm-api mail-test you@example.com` sends a test with them.

### Sign in with Google

People can sign in with their Google account instead of a password (the sign-in page shows **Continue with Google** once this is set up). It is free; you create the "OAuth client" once in Google Cloud:

1. Open https://console.cloud.google.com/apis/credentials and pick or create a project.
2. **OAuth consent screen**: choose *External*, enter the app name and your email. While the app is in *Testing*, add the Google accounts that may sign in as test users (or publish the app).
3. **Create credentials → OAuth client ID → Web application.** Under *Authorized redirect URIs* add exactly `http://localhost:8080/api/v1/auth/google/callback` (on a server: `https://your-domain/api/v1/auth/google/callback`).
4. Run **`run-crm-local.bat google`** (with the installer: **Set up Google sign-in for Ledger CRM** in the Start menu) and paste the Client ID and Client secret. It saves them and restarts the CRM. With Docker, put `GOOGLE_CLIENT_ID=` and `GOOGLE_CLIENT_SECRET=` in `.env` and restart.

How it behaves: the email Google has verified decides the account. An existing account with that email signs straight in (two-step verification is still asked for when it is on). A new email gets a new account, unless sign-up is switched off (`ALLOW_SIGNUP=false`), in which case only invited people get in. An account made through Google has no password; "Forgot password?" sets one if wanted. Under the hood this is the OpenID Connect code flow with PKCE, a one-time state and nonce in an encrypted cookie, and the ID token checked for issuer, audience, expiry, nonce and a verified email.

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

How to use each part of the app, with examples: [docs/USER_GUIDE.md](docs/USER_GUIDE.md) (the same guide is in the app, behind the **i** next to every page title and under **Help & guide**).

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

**The desktop window** (`desktop-app/`, Tauri 2): run `run-crm-local.bat` once (it fills `.local`), then `cd desktop-app && cargo run`. It starts `ledger-crm` from next to itself, or else from the `.local` folder of the checkout it was built in; point `LEDGER_LAUNCHER` at another program to try it (anything that prints progress lines, prints `Ledger CRM is running: http://localhost:3000` when ready, and stops when its stdin closes). On Linux it needs `libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libxdo-dev`.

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
