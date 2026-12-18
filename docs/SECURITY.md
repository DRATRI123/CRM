# Security

This document records how the platform protects tenants' data and what the Phase 12b security review found and changed. To report a vulnerability, contact the operators of your installation privately. Do not open a public issue.

## Controls in place

| Area | Control |
|---|---|
| **Tenant isolation** | Every company table has PostgreSQL row-level security keyed on the request's company. The API connects as `crm_app` (no `BYPASSRLS`). Migrations run as `crm_owner`, which the API refuses to use in production. `crm-api verify` fails if any company table lacks RLS. Cross-tenant tests cover every module. |
| **Authorisation** | Role permissions plus record scope (own / team / branch / department / company), enforced in SQL by the same policies the UI reads. Field-level restrictions on sensitive HR data. |
| **Passwords** | Argon2id with a password policy. Lockout after `MAX_FAILED_LOGINS` for `LOCKOUT_MINUTES`. Rate limits per IP and per email on sign-in, sign-up, refresh, password reset and MFA (shared through Redis). |
| **Sessions** | Short-lived access tokens (15 min) held in memory only. The refresh token is in an `HttpOnly`, `Secure`, `SameSite=Strict` cookie scoped to the refresh path, and refresh also needs a custom header (`x-csrf-protection`) that cross-site forms cannot send. Refresh tokens rotate, and reuse revokes the session. |
| **MFA** | TOTP with recovery codes. Secrets are encrypted at rest. |
| **Encryption at rest** | AES-256-GCM for MFA secrets, salaries and integration credentials. Each value records its key id, so keys rotate without downtime (`crm-api rotate-keys`). |
| **Transport** | Caddy terminates TLS with automatic certificates and HSTS. Production refuses http for CORS origins, storage and messaging endpoints. |
| **Browser** | The API sends `default-src 'none'; frame-ancestors 'none'`, `nosniff`, `no-referrer` and `no-store`. Files are served with a sandboxing CSP. The web app sends the CSP below plus `X-Frame-Options: DENY`, `nosniff`, a strict referrer policy and a restrictive permissions policy. |
| **Uploads** | Type allow-list checked against the file's content, a size limit, and private storage served only through the API with permission checks. |
| **Outbound calls** | Webhooks and integrations refuse private, loopback and link-local addresses in production (SSRF). Webhook deliveries are signed with HMAC-SHA256 and a timestamp. |
| **Auditing** | Every change to business data is recorded with who, when, from where and the field diff. The log is partitioned monthly and kept per company for 1–10 years. |
| **Offline data** | Off by default; turned on per person and per device. Kept in that browser's IndexedDB under the user's id. Signing out deletes it, and turning offline use off deletes the cached records. API responses are never stored by the service worker. |
| **Supply chain** | `Cargo.lock` and `package-lock.json` are committed, and CI builds with `--locked` / `npm ci`. CI runs `cargo audit` and `npm audit`. Release images carry an SBOM and provenance attestation. Containers run as non-root users. |

### Web app Content Security Policy

```
default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline';
img-src 'self' data: blob:; font-src 'self'; connect-src 'self' [API origin];
frame-src 'self' blob:; media-src 'self' blob:; worker-src 'self'; manifest-src 'self';
object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'
```

Scripts need `'unsafe-inline'` because the pages are pre-rendered static files with inline Next.js bootstrap scripts, so per-request nonces are not possible. Everything else is restricted to the app's own origin. React escapes all rendered text, and the app never renders HTML from data. `blob:` frames and images are the in-browser previews of documents fetched through the API; `data:` images are the MFA QR code.

## Phase 12b review: findings and changes

| # | Finding | Severity | Change |
|---|---|---|---|
| 1 | With `TRUST_PROXY` on, the client address was the **left-most** `X-Forwarded-For` entry. The client controls that entry, so behind a proxy that appends to the header, anyone could choose their own address. That bypasses per-IP sign-in and sign-up rate limits and puts a false address in audit entries and sessions. | High | The address is now the entry `TRUSTED_PROXY_HOPS` places from the right (default 1), which is the part our own proxies write. The production Caddy setup replaces the header with the real peer, verified with a forged header. Unit-tested. |
| 2 | The web app had no Content Security Policy. | Medium | Added the policy above. Checked in a browser across the main pages, the PDF preview and MFA enrolment, with no violations. |
| 3 | With the API on the same origin as the web app, the offline service worker's catch-all branch would have cached authenticated API responses in a shared cache. | High (caught before release) | The service worker ignores `/api/` and `/health/` and handles only the app's own pages and static files. Personal data is cached only by the app, per user, and only when that person turned offline use on. |
| 4 | Next.js 15 bundles PostCSS 8.4.31 (GHSA-qx2v-qp2m-jg93, GHSA-6g55-p6wh-862q, GHSA-r28c-9q8g-f849, GHSA-fxqj-rqcc-2cmp). It is used only at build time on our own CSS, so it was not exploitable. | Low | An npm `overrides` entry pins PostCSS ≥ 8.5.35. `npm audit` reports 0 vulnerabilities. |
| 5 | `cargo audit` reports `rsa` (RUSTSEC-2023-0071) and `libsqlite3-sys` (RUSTSEC-2026-0459). | None in practice | Both come from sqlx's optional MySQL and SQLite drivers, which are not compiled (`cargo tree -i` finds no path). They are recorded as reviewed exceptions in `backend/.cargo/audit.toml`. `chrono` is flagged as unmaintained, with no replacement yet; it is used through sqlx and the spreadsheet importer. |
| 6 | The declared minimum Rust version (1.88) was below what a dependency needs (1.89). | Build hygiene | `rust-version = "1.89"`. Images build with the same toolchain as the tests (1.97). |
| 7 | Container healthchecks were missing, so the proxy could send traffic to an API that was not up yet. | Availability | `crm-api health` (no secrets needed), plus healthchecks for the web and intelligence images. Caddy starts only after the API and web are healthy. |

### Checked with no change needed

- **CORS:** an explicit allow-list with credentials. An unknown origin gets no `Access-Control-Allow-Origin`.
- **Cookies:** as listed above. `Secure` is forced in production.
- **SQL:** every query is parameterised through sqlx. Dynamic sorting and filtering use allow-listed column names.
- **Secrets in logs:** the configuration's `Debug` output redacts secrets, and API keys and tokens are stored only as hashes.
- **Error responses:** errors carry a stable code and a request id, never stack traces or SQL.
- **The internal intelligence service:** it is reached only inside the network. Calls are signed with `INTELLIGENCE_INTERNAL_SECRET`, and when the assistant calls the core API back it does so with the user's own permissions.

## Operating securely

- Keep `.env` files out of version control (`.gitignore` already does). Keep a copy of `DATA_ENCRYPTION_KEY` outside the host. Rotate secrets as in [RUNBOOKS.md](RUNBOOKS.md#rotate-other-secrets).
- Set `ALLOW_SIGNUP=false` once your companies exist.
- Ask administrators to turn on MFA (Account → Security).
- Turn on versioning on the documents bucket, and copy backups to a separate account or region.
- Watch the dependency audits in CI, and upgrade promptly when they fail.
